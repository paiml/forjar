//! A board left open: what it shows as the clock moves and fetches fail.

use forjar_arbiter_web::live::{Board, Failure, View, ANSWER_STALE_S};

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
    let board = answered();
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
    assert!(view.rows.iter().all(|r| r.age == "1m 40s"), "{view:?}");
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
