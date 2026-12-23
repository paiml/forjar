//! A board left open: what it shows as the clock moves and fetches fail.

use forjar_arbiter_web::live::{fetched, Board, Failure, View, ANSWER_STALE_S, FETCH_EVERY_S};

/// When the good answer arrives.
const T: u64 = 10_000;

/// A feed made at `at`: one value that stays fresh for ten minutes, one never measured.
fn body(at: u64) -> String {
    format!(
        r#"{{"schema": "board/feed-v1", "generated_at": {at}, "facts": {{
  "demo-load": {{"value": {{"measured": 1}}, "measured_at": {at}, "source": "demo-probe", "max_age_s": 600}},
  "demo-none": {{"value": "not_measured", "measured_at": {at}, "source": "demo-probe", "max_age_s": 600}}
}}}}"#
    )
}

fn answered() -> Board {
    let mut board = Board::default();
    board.answer(T, Ok(&body(T)));
    board
}

/// The age column.
fn ages(view: &View) -> Vec<&str> {
    view.rows.iter().map(|r| r.age.as_str()).collect()
}

/// Word and greyness of each row.
fn words(view: &View) -> Vec<(&str, bool)> {
    view.rows.iter().map(|r| (r.word, r.grey)).collect()
}

const FRESH: [(&str, bool); 2] = [("fresh", false), ("not measured", true)];
const GREY: [(&str, bool); 2] = [("stale", true), ("not measured", true)];

#[test]
fn no_row_is_shown_before_the_first_good_answer() {
    let mut board = Board::default();
    let view = board.view(T);
    assert!(view.rows.is_empty());
    assert_eq!(view.status.as_deref(), Some("waiting for the feed"));
    for (fetched, why) in [
        (Err(Failure::NoAnswer), "no answer"),
        (Err(Failure::Status(503)), "answered 503"),
        (Ok("{"), "answer not parsed"),
    ] {
        board.answer(T, fetched);
        let view = board.view(T + 100);
        assert!(view.rows.is_empty(), "{why}");
        assert_eq!(view.status.as_deref(), Some(why));
    }
}

#[test]
fn a_board_left_open_turns_stale() {
    let mut board = answered();
    let view = board.view(T + ANSWER_STALE_S);
    assert_eq!(
        (words(&view), view.status.as_deref()),
        (FRESH.to_vec(), None)
    );
    let view = board.view(T + ANSWER_STALE_S + 1);
    assert_eq!(words(&view), GREY);
    assert_eq!(view.status.as_deref(), Some("last answer 16s ago"));
    // The ages go on climbing.
    let view = board.view(T + 100);
    assert_eq!(ages(&view), ["1m 40s", "-"]);
}

#[test]
fn each_kind_of_failure_is_named_at_once_and_greys_after_fifteen_seconds() {
    for (fetched, why) in [
        (Err(Failure::NoAnswer), "no answer"),
        (Err(Failure::Status(503)), "answered 503"),
        (Ok("[]"), "answer not parsed"),
    ] {
        let mut board = answered();
        board.answer(T + 5, fetched);
        let view = board.view(T + 15);
        assert_eq!(words(&view), FRESH, "{why}");
        let said = format!("{why}, last answer 15s ago");
        assert_eq!(view.status, Some(said));
        let view = board.view(T + 16);
        assert_eq!(words(&view), GREY, "{why}");
        let said = format!("{why}, last answer 16s ago");
        assert_eq!(view.status, Some(said));
    }
}

#[test]
fn one_failure_between_two_good_answers_leaves_the_rows_fresh() {
    let mut board = answered();
    board.answer(T + 5, Err(Failure::NoAnswer));
    assert_eq!(words(&board.view(T + 9)), FRESH);
    board.answer(T + 10, Ok(&body(T + 10)));
    let view = board.view(T + 20);
    assert_eq!(
        (words(&view), view.status.as_deref()),
        (FRESH.to_vec(), None)
    );
}

#[test]
fn a_feed_older_than_its_limit_is_grey_though_just_answered() {
    for (late, rows, said) in [(45, FRESH, None), (46, GREY, Some("feed is 46s old"))] {
        let mut board = Board::default();
        board.answer(T + late, Ok(&body(T)));
        let view = board.view(T + late);
        assert_eq!(words(&view), rows, "{late}");
        assert_eq!(view.status.as_deref(), said);
    }
}

#[test]
fn a_clock_behind_the_answer_trusts_nothing() {
    let view = answered().view(T - 1);
    assert_eq!(words(&view), GREY);
    assert_eq!(view.status.as_deref(), Some("last answer: age unknown"));
}

#[test]
fn one_fetch_at_a_time_and_five_seconds_apart() {
    let mut board = Board::default();
    assert!(board.due(T));
    board.sent(T);
    assert!(!board.due(T + 100), "one is open");
    board.answer(T + 1, Err(Failure::NoAnswer));
    assert!(!board.due(T + FETCH_EVERY_S - 1));
    assert!(board.due(T + FETCH_EVERY_S));
    assert!(board.due(T - 1), "a clock that went back");
}

#[test]
fn only_a_200_with_a_body_is_an_answer() {
    let body = || Some("{}".to_string());
    assert_eq!(fetched(200, body()), Ok("{}".to_string()));
    assert_eq!(fetched(200, None), Err(Failure::NotParsed));
    assert_eq!(fetched(0, body()), Err(Failure::NoAnswer));
    assert_eq!(fetched(404, body()), Err(Failure::Status(404)));
}

#[test]
fn an_answer_is_as_old_as_its_fetch() {
    // The page was frozen: what was asked for at T is only seen 100 s later.
    let mut board = Board::default();
    board.sent(T);
    board.answer(T + 100, Ok(&body(T)));
    let view = board.view(T + 100);
    assert_eq!(words(&view), GREY);
    assert_eq!(view.status.as_deref(), Some("last answer 1m 40s ago"));
    assert!(board.due(T + 100), "the next fetch starts in the same tick");
}

/// The view after the clock was seen going back: every row grey, no age trusted.
fn assert_clock_lost(view: &View, status: &str) {
    assert_eq!(words(view), GREY, "{status}");
    assert_eq!(view.status.as_deref(), Some(status));
    assert_eq!(ages(view), ["age unknown", "-"], "{status}");
}

const LOST: &str = "last answer: age unknown";

#[test]
fn a_clock_set_back_after_a_failure_does_not_refresh_the_rows() {
    let mut board = answered();
    board.answer(T + 5, Err(Failure::NoAnswer));
    assert_eq!(words(&board.view(T + 100)), GREY);
    assert_clock_lost(&board.view(T + 5), "no answer, last answer: age unknown");
}

#[test]
fn a_small_step_back_greys_every_row_until_the_next_good_answer() {
    let mut board = answered();
    assert_eq!(words(&board.view(T + 14)), FRESH);
    assert_clock_lost(&board.view(T + 1), LOST);
    // Time going on again does not give the trust back.
    assert_clock_lost(&board.view(T + 2), LOST);
    board.answer(T + 3, Ok(&body(T + 3)));
    let view = board.view(T + 3);
    assert_eq!(
        (words(&view), view.status.as_deref()),
        (FRESH.to_vec(), None)
    );
}

#[test]
fn a_step_back_seen_only_by_a_failed_fetch_is_remembered() {
    let mut board = answered();
    board.view(T + 10);
    board.answer(T + 4, Err(Failure::NoAnswer));
    assert_clock_lost(&board.view(T + 12), "no answer, last answer: age unknown");
}

#[test]
fn a_feed_made_after_the_clock_is_of_unknown_age() {
    let mut board = Board::default();
    board.answer(T, Ok(&body(T + 30)));
    let view = board.view(T);
    assert_eq!(words(&view), GREY);
    assert_eq!(view.status.as_deref(), Some("feed: age unknown"));
}

/// A board whose next fetch was sent at `T + 10` and is still open.
fn asking() -> Board {
    let mut board = answered();
    board.sent(T + 10);
    board
}

#[test]
fn ticks_after_a_fetch_was_sent_are_not_a_step_back() {
    // The answer is dated to T + 10; the ticks while it is open have seen later clocks.
    let mut board = asking();
    board.view(T + 11);
    board.view(T + 13);
    board.answer(T + 13, Ok(&body(T + 10)));
    let view = board.view(T + 14);
    assert_eq!(
        (words(&view), view.status.as_deref()),
        (FRESH.to_vec(), None)
    );
}

#[test]
fn an_answer_to_a_fetch_sent_before_a_step_back_is_not_trusted() {
    // Seen by a tick while the fetch is open, or only as the answer arrives.
    for tick in [true, false] {
        let mut board = asking();
        board.view(T + 12);
        if tick {
            board.view(T + 1);
        }
        let arrives = if tick { T + 13 } else { T + 11 };
        board.answer(arrives, Ok(&body(T + 10)));
        assert_clock_lost(&board.view(arrives + 1), LOST);
        // The next fetch is sent on the new clock, and its answer counts.
        board.sent(T + 18);
        board.answer(T + 18, Ok(&body(T + 18)));
        let view = board.view(T + 19);
        assert_eq!(
            (words(&view), view.status.as_deref()),
            (FRESH.to_vec(), None),
            "{tick}"
        );
    }
}

#[test]
fn a_step_back_seen_only_by_the_fetch_timer_is_remembered() {
    // A hidden page draws nothing: between two fetches only due() looks at the clock.
    let mut board = asking();
    board.answer(T + 10, Ok(&body(T + 10)));
    assert!(!board.due(T + 14));
    assert!(!board.due(T + 11));
    assert_clock_lost(&board.view(T + 12), LOST);
}
