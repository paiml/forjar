//! What the runs of a full-run workflow say of one main: green, red or unclear, how old and
//! how far behind. What is in doubt is never green. Every name is invented.

use forjar_arbiter::github::{judged, outcome, worded, Full, Outcome, Run, OLD_S};
use serde_json::{json, Value};

const NOW: u64 = 1_700_000_000;

fn node(status: &str, conclusion: Value) -> Value {
    json!({"status": status, "conclusion": conclusion})
}

#[test]
fn every_status_and_conclusion_has_one_outcome() {
    let completed = [
        ("success", Outcome::Passed),
        ("failure", Outcome::Failed),
        ("timed_out", Outcome::Failed),
        ("startup_failure", Outcome::Failed),
        ("action_required", Outcome::Failed),
        ("skipped", Outcome::Aside),
        ("neutral", Outcome::Aside),
        // A run cut off at its time limit is reported as cancelled.
        ("cancelled", Outcome::Unjudged),
        ("stale", Outcome::Unjudged),
        ("a_new_word", Outcome::Unjudged),
    ];
    for (word, want) in completed {
        assert_eq!(outcome(&node("completed", json!(word))), want, "{word}");
    }
    for status in ["queued", "in_progress", "waiting", "pending", "requested"] {
        let got = outcome(&node(status, Value::Null));
        assert_eq!(got, Outcome::Running, "{status}");
    }
    for unreadable in [
        node("completed", Value::Null),
        node("a_new_word", Value::Null),
    ] {
        assert_eq!(outcome(&unreadable), Outcome::Unjudged, "{unreadable}");
    }
    assert_eq!(outcome(&Value::Null), Outcome::Unjudged);
}

/// A run that ended `ago` minutes before now.
fn run(outcome: Outcome, ago: u64) -> Run {
    Run {
        outcome,
        sha: format!("demo-{ago}"),
        ended: Some(NOW - ago * 60),
    }
}

/// What is said of these runs, newest first, `behind` commits from the head.
fn said(runs: &[Run], behind: Option<u64>) -> Option<Full> {
    judged(runs).map(|j| worded(&j, behind, NOW))
}

fn full(red: Option<bool>, said: &str) -> Option<Full> {
    let said = said.to_string();
    Some(Full { red, said })
}

#[test]
fn the_newest_judged_run_words_the_row() {
    use Outcome::{Failed, Passed};
    let got = said(&[run(Passed, 180), run(Failed, 600)], Some(12));
    assert_eq!(got, full(Some(false), "green, 3h 0m ago, 12 behind"));
    let got = said(&[run(Failed, 5), run(Passed, 600)], Some(0));
    assert_eq!(got, full(Some(true), "red, 5m ago, 0 behind"));
    let got = said(&[run(Passed, 5)], None);
    assert_eq!(got, full(Some(false), "green, 5m ago, ? behind"));
    assert_eq!(
        judged(&[run(Passed, 5)]).map(|j| j.sha),
        Some("demo-5".into())
    );
}

#[test]
fn a_cancelled_run_above_a_green_one_is_unclear_and_above_a_red_one_stays_red() {
    use Outcome::{Failed, Passed, Unjudged};
    let got = said(&[run(Unjudged, 1), run(Passed, 540)], Some(12));
    let want = "unclear: newest not judged, green 9h 0m ago, 12 behind";
    assert_eq!(got, full(None, want));
    let got = said(&[run(Unjudged, 1), run(Failed, 540)], Some(12));
    let want = "red, newer unchecked, 9h 0m ago, 12 behind";
    assert_eq!(got, full(Some(true), want));
}

#[test]
fn a_run_still_going_does_not_hide_the_last_finished_one() {
    use Outcome::{Failed, Passed, Running, Unjudged};
    let got = said(&[run(Running, 1), run(Failed, 30)], Some(2));
    assert_eq!(got, full(Some(true), "red, running, 30m ago, 2 behind"));
    let got = said(&[run(Running, 1), run(Passed, 30)], Some(2));
    assert_eq!(got, full(Some(false), "green, running, 30m ago, 2 behind"));
    let got = said(
        &[run(Running, 1), run(Unjudged, 2), run(Passed, 30)],
        Some(2),
    );
    let want = "unclear, running: newest not judged, green 30m ago, 2 behind";
    assert_eq!(got, full(None, want));
}

#[test]
fn skipped_runs_are_passed_over_and_nothing_judged_is_nothing() {
    use Outcome::{Aside, Passed, Running, Unjudged};
    let got = said(&[run(Aside, 1), run(Passed, 30)], Some(2));
    assert_eq!(got, full(Some(false), "green, 30m ago, 2 behind"));
    for runs in [
        vec![],
        vec![run(Aside, 1)],
        vec![run(Running, 1), run(Unjudged, 2)],
    ] {
        assert_eq!(said(&runs, Some(0)), None);
    }
    // A run with no time that can be read says nothing, and no older one stands in for it.
    let mut undated = run(Passed, 1);
    undated.ended = None;
    assert_eq!(said(&[undated, run(Passed, 30)], Some(0)), None);
}

#[test]
fn an_old_run_says_old_and_an_old_red_stays_red() {
    use Outcome::{Failed, Passed, Unjudged};
    let limit = OLD_S / 60;
    assert_eq!(OLD_S, 26 * 3600);
    let got = said(&[run(Passed, limit)], Some(1));
    assert_eq!(got, full(Some(false), "green, 1d 2h ago, 1 behind"));
    let got = said(&[run(Passed, limit + 1)], Some(1));
    assert_eq!(got, full(None, "old: green, 1d 2h ago, 1 behind"));
    let got = said(&[run(Failed, limit + 1)], Some(1));
    assert_eq!(got, full(Some(true), "old: red, 1d 2h ago, 1 behind"));
    let got = said(&[run(Unjudged, 1), run(Passed, limit + 1)], Some(1));
    let want = "old: unclear: newest not judged, green 1d 2h ago, 1 behind";
    assert_eq!(got, full(None, want));
}

#[test]
fn a_run_being_run_again_is_unclear_over_a_green_one_and_red_over_a_red_one() {
    use Outcome::{Failed, Passed, Rerun};
    let got = said(&[run(Rerun, 1), run(Passed, 30)], Some(2));
    let want = "unclear, running: newest not judged, green 30m ago, 2 behind";
    assert_eq!(got, full(None, want));
    let got = said(&[run(Rerun, 1), run(Failed, 30)], Some(2));
    let want = "red, running, newer unchecked, 30m ago, 2 behind";
    assert_eq!(got, full(Some(true), want));
}

#[test]
fn a_result_of_the_head_of_main_is_not_old() {
    use Outcome::{Failed, Passed};
    let days = 5 * 24 * 60;
    let got = said(&[run(Passed, days)], Some(0));
    assert_eq!(got, full(Some(false), "green, 5d 0h ago, 0 behind"));
    let got = said(&[run(Failed, days)], Some(0));
    assert_eq!(got, full(Some(true), "red, 5d 0h ago, 0 behind"));
    let got = said(&[run(Passed, days)], None);
    assert_eq!(got, full(None, "old: green, 5d 0h ago, ? behind"));
}

#[test]
fn a_missing_job_is_said_near_the_start_of_the_row() {
    use Outcome::{Failed, Passed};
    let lacking = |outcome| {
        let mut run = judged(&[run(outcome, 30)]).expect("judged");
        run.missing = true;
        worded(&run, Some(2), NOW)
    };
    let want = "unclear: job missing, green 30m ago, 2 behind";
    assert_eq!(Some(lacking(Passed)), full(None, want));
    let want = "red, job missing, 30m ago, 2 behind";
    assert_eq!(Some(lacking(Failed)), full(Some(true), want));
}
