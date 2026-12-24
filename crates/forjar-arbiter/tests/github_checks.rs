//! What the checks of one commit say: red, green, running or unknown. What is in doubt is
//! never green. Every name is invented.

use forjar_arbiter::github::{judge, Commit};
use serde_json::{json, Value};

fn run(name: &str, status: &str, conclusion: Value) -> Value {
    json!({"name": name, "status": status, "conclusion": conclusion})
}

fn done(conclusion: &str) -> Value {
    run("demo-job", "COMPLETED", json!(conclusion))
}

fn open() -> Value {
    run("demo-slow", "IN_PROGRESS", Value::Null)
}

/// A commit with these checks, all of them in the list, and GitHub's own sum of them.
fn commit(sum: Value, checks: Vec<Value>) -> Value {
    let contexts = json!({"pageInfo": {"hasNextPage": false}, "nodes": checks});
    json!({"statusCheckRollup": {"state": sum, "contexts": contexts}})
}

fn said(checks: Vec<Value>) -> Commit {
    judge(&commit(json!("SUCCESS"), checks))
}

fn red(jobs: &[&str], running: bool) -> Commit {
    let jobs = jobs.iter().map(|j| j.to_string()).collect();
    Commit::Red { jobs, running }
}

#[test]
fn every_way_of_failing_is_red() {
    for word in ["FAILURE", "TIMED_OUT", "STARTUP_FAILURE", "ACTION_REQUIRED"] {
        assert_eq!(said(vec![done(word)]), red(&["demo-job"], false), "{word}");
    }
    for state in ["FAILURE", "ERROR"] {
        let status = json!({"context": "demo-status", "state": state});
        assert_eq!(said(vec![status]), red(&["demo-status"], false), "{state}");
    }
}

#[test]
fn a_failed_check_is_red_while_others_still_run() {
    let got = said(vec![open(), done("FAILURE"), done("SUCCESS")]);
    assert_eq!(got, red(&["demo-job"], true));
}

#[test]
fn an_unfinished_check_is_running_never_green() {
    let queued = run("demo-job", "QUEUED", Value::Null);
    let pending = json!({"context": "demo-status", "state": "PENDING"});
    for unfinished in [open(), queued, pending] {
        let got = said(vec![done("SUCCESS"), unfinished.clone()]);
        assert_eq!(got, Commit::Running, "{unfinished}");
    }
}

#[test]
fn a_check_that_judged_nothing_is_never_green() {
    let in_doubt = [
        vec![done("SUCCESS"), done("CANCELLED")],
        vec![done("SUCCESS"), done("STALE")],
        vec![done("SUCCESS"), done("A_NEW_WORD")],
        vec![
            done("SUCCESS"),
            json!({"context": "demo-status", "state": "A_NEW_WORD"}),
        ],
        vec![done("SKIPPED"), done("NEUTRAL")],
        vec![],
    ];
    for checks in in_doubt {
        assert_eq!(said(checks.clone()), Commit::Unknown, "{checks:?}");
    }
    let bare = json!({"statusCheckRollup": null});
    assert_eq!(judge(&bare), Commit::Unknown);
}

#[test]
fn skipped_and_neutral_checks_count_neither_way() {
    let beside = vec![done("SKIPPED"), done("NEUTRAL"), done("SUCCESS")];
    assert_eq!(said(beside), Commit::Green);
}

#[test]
fn the_sum_of_github_and_an_unread_page_are_doubts() {
    let with = |sum: &str| judge(&commit(json!(sum), vec![done("SUCCESS")]));
    assert_eq!(with("SUCCESS"), Commit::Green);
    assert_eq!(with("FAILURE"), Commit::Unknown);
    assert_eq!(with("ERROR"), Commit::Unknown);
    // A required check that has not reported leaves GitHub's own sum open.
    assert_eq!(with("EXPECTED"), Commit::Running);
    assert_eq!(with("PENDING"), Commit::Running);
    let mut more = commit(json!("SUCCESS"), vec![done("SUCCESS")]);
    more["statusCheckRollup"]["contexts"]["pageInfo"]["hasNextPage"] = json!(true);
    assert_eq!(judge(&more), Commit::Unknown);
    more["statusCheckRollup"]["contexts"]["nodes"] = json!([done("FAILURE")]);
    assert_eq!(judge(&more), red(&["demo-job"], false));
}

#[test]
fn only_a_sum_that_says_success_is_green() {
    for sum in [Value::Null, json!("A_NEW_WORD"), json!(1)] {
        let got = judge(&commit(sum.clone(), vec![done("SUCCESS")]));
        assert_eq!(got, Commit::Unknown, "{sum}");
    }
}

/// More checks than are read, all that were read green, and GitHub's sum `sum`.
fn cut_short(sum: &str, checks: Vec<Value>) -> Value {
    let mut commit = commit(json!(sum), checks);
    commit["statusCheckRollup"]["contexts"]["pageInfo"]["hasNextPage"] = json!(true);
    commit
}

#[test]
fn a_failure_past_the_checks_read_is_red() {
    let unread = "(failed check not read)";
    for sum in ["FAILURE", "ERROR"] {
        let got = judge(&cut_short(sum, vec![done("SUCCESS")]));
        assert_eq!(got, red(&[unread], false), "{sum}");
        let got = judge(&cut_short(sum, vec![done("SUCCESS"), open()]));
        assert_eq!(got, red(&[unread], true), "{sum}");
    }
    // A page whose end is not said is not whole.
    let mut silent = cut_short("FAILURE", vec![done("SUCCESS")]);
    silent["statusCheckRollup"]["contexts"]["pageInfo"] = Value::Null;
    assert_eq!(judge(&silent), red(&[unread], false));
}

#[test]
fn only_red_and_green_give_a_colour() {
    assert_eq!(red(&["demo-job"], true).red(), Some(true));
    assert_eq!(Commit::Green.red(), Some(false));
    assert_eq!(Commit::Running.red(), None);
    assert_eq!(Commit::Unknown.red(), None);
}
