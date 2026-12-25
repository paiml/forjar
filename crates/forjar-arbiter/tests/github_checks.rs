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

/// The suite of one workflow run, started by `event`.
fn suite(event: &str, status: &str, conclusion: Value) -> Value {
    json!({"status": status, "conclusion": conclusion, "workflowRun": {"event": event}})
}

fn push(status: &str, conclusion: Value) -> Value {
    suite("push", status, conclusion)
}

/// A list of suites, all of them in it.
fn suites(nodes: Vec<Value>) -> Value {
    json!({"pageInfo": {"hasNextPage": false}, "nodes": nodes})
}

/// A commit with these checks, all of them in the list, and GitHub's own sum of them.
fn commit(sum: Value, checks: Vec<Value>) -> Value {
    let contexts = json!({"pageInfo": {"hasNextPage": false}, "nodes": checks});
    let runs = suites(vec![push("COMPLETED", json!("SUCCESS"))]);
    json!({"statusCheckRollup": {"state": sum, "contexts": contexts}, "checkSuites": runs})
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

/// A commit with these checks and, beside its green push run, one more suite.
fn with_run(checks: Vec<Value>, run: Value) -> Commit {
    let green = push("COMPLETED", json!("SUCCESS"));
    let mut commit = commit(json!("SUCCESS"), checks);
    commit["checkSuites"] = suites(vec![green, run]);
    judge(&commit)
}

/// A commit whose checks are green, with one more suite.
fn beside(run: Value) -> Commit {
    with_run(vec![done("SUCCESS")], run)
}

const NO_CHECK: &str = "(failed run without a check)";

#[test]
fn a_push_run_that_waits_without_a_check_is_running() {
    for status in ["PENDING", "QUEUED", "IN_PROGRESS", "WAITING", "REQUESTED"] {
        let got = beside(push(status, Value::Null));
        assert_eq!(got, Commit::Running, "{status}");
    }
}

#[test]
fn a_push_run_that_judged_nothing_is_never_green() {
    let done_with = |word: Value| push("COMPLETED", word);
    let in_doubt = [
        done_with(json!("CANCELLED")),
        done_with(json!("STALE")),
        done_with(json!("A_NEW_WORD")),
        done_with(Value::Null),
        json!({"workflowRun": {"event": "push"}}),
        json!({"status": "COMPLETED", "conclusion": "SUCCESS", "workflowRun": {}}),
        json!({"status": "QUEUED"}),
        Value::Null,
    ];
    for run in in_doubt {
        assert_eq!(beside(run.clone()), Commit::Unknown, "{run}");
    }
}

#[test]
fn a_push_run_that_failed_without_a_check_is_red() {
    for word in ["FAILURE", "TIMED_OUT", "STARTUP_FAILURE", "ACTION_REQUIRED"] {
        let got = beside(push("COMPLETED", json!(word)));
        assert_eq!(got, red(&[NO_CHECK], false), "{word}");
    }
    let failed = || push("COMPLETED", json!("STARTUP_FAILURE"));
    let got = with_run(vec![done("SUCCESS"), open()], failed());
    assert_eq!(got, red(&[NO_CHECK], true));
    // A listed failed check keeps its name, alone.
    let got = with_run(vec![done("FAILURE")], failed());
    assert_eq!(got, red(&["demo-job"], false));
    // A failure counted past the checks read is named before a failed run.
    let mut past = commit(json!("FAILURE"), vec![done("SUCCESS")]);
    past["statusCheckRollup"]["contexts"]["pageInfo"]["hasNextPage"] = json!(true);
    past["checkSuites"] = suites(vec![failed()]);
    assert_eq!(judge(&past), red(&["(failed check not read)"], false));
    // A run that waits beside a failed check is still going.
    let got = with_run(vec![done("FAILURE")], push("PENDING", Value::Null));
    assert_eq!(got, red(&["demo-job"], true));
}

#[test]
fn only_the_runs_of_a_push_are_looked_at() {
    let queued = json!({"status": "QUEUED", "conclusion": null, "workflowRun": null});
    let aside = [
        queued,
        suite("schedule", "COMPLETED", json!("CANCELLED")),
        suite("workflow_dispatch", "COMPLETED", json!("FAILURE")),
        suite("schedule", "PENDING", Value::Null),
        push("COMPLETED", json!("SKIPPED")),
        push("COMPLETED", json!("NEUTRAL")),
    ];
    for run in aside {
        assert_eq!(beside(run.clone()), Commit::Green, "{run}");
    }
}

#[test]
fn a_run_alone_never_makes_a_commit_green() {
    let green = || push("COMPLETED", json!("SUCCESS"));
    let got = with_run(vec![done("SKIPPED")], green());
    assert_eq!(got, Commit::Unknown);
    let bare = json!({"statusCheckRollup": null, "checkSuites": suites(vec![green()])});
    assert_eq!(judge(&bare), Commit::Unknown);
}

#[test]
fn a_suite_list_that_is_not_whole_is_never_green() {
    let green = commit(json!("SUCCESS"), vec![done("SUCCESS")]);
    let green_run = push("COMPLETED", json!("SUCCESS"));
    let lists = [
        Value::Null,
        json!({}),
        json!({"pageInfo": {"hasNextPage": false}, "nodes": "none"}),
        json!({"pageInfo": {"hasNextPage": true}, "nodes": [green_run]}),
        json!({"pageInfo": null, "nodes": [green_run]}),
    ];
    for list in lists {
        let mut commit = green.clone();
        commit["checkSuites"] = list.clone();
        assert_eq!(judge(&commit), Commit::Unknown, "{list}");
    }
    // What a cut list does hold still counts.
    let mut cut = green.clone();
    let failed = push("COMPLETED", json!("FAILURE"));
    cut["checkSuites"] = json!({"pageInfo": {"hasNextPage": true}, "nodes": [failed]});
    assert_eq!(judge(&cut), red(&[NO_CHECK], false));
}

/// A green commit whose list of suites is cut, as `more` says it, with a green push run made
/// at each of `at`, and `run` made with the second.
fn cut_suites(more: Value, at: &[Value], run: Option<Value>) -> Commit {
    let made = |at: &Value, mut suite: Value| {
        suite["createdAt"] = at.clone();
        suite
    };
    let green = || push("COMPLETED", json!("SUCCESS"));
    let mut nodes: Vec<Value> = at.iter().map(|at| made(at, green())).collect();
    nodes.extend(run.map(|run| made(&at[1], run)));
    nodes.sort_by_key(|suite| at.iter().position(|at| *at == suite["createdAt"]));
    let mut commit = commit(json!("SUCCESS"), vec![done("SUCCESS")]);
    commit["checkSuites"] = json!({"pageInfo": {"hasNextPage": more}, "nodes": nodes});
    judge(&commit)
}

/// Times of the day of 14 November 2023, one for each `HH:MM:SS`.
fn times(of: [&str; 3]) -> Vec<Value> {
    of.iter()
        .map(|t| json!(format!("2023-11-14T{t}Z")))
        .collect()
}

#[test]
fn a_cut_list_of_suites_counts_when_it_spans_ten_minutes() {
    let cut = json!(true);
    let good = times(["22:00:00", "22:00:03", "22:10:00"]);
    assert_eq!(cut_suites(cut.clone(), &good, None), Commit::Green);
    let cancelled = push("COMPLETED", json!("CANCELLED"));
    let got = cut_suites(cut.clone(), &good, Some(cancelled));
    assert_eq!(got, Commit::Unknown);
    let waiting = push("PENDING", Value::Null);
    let got = cut_suites(cut.clone(), &good, Some(waiting));
    assert_eq!(got, Commit::Running);
    // Whether there is more is not said.
    assert_eq!(cut_suites(Value::Null, &good, None), Commit::Unknown);
}

#[test]
fn a_cut_list_of_suites_that_may_have_lost_a_run_is_never_green() {
    let mut unread = times(["22:00:00", "22:00:03", "22:20:00"]);
    unread[1] = json!("soon");
    let mut missing = unread.clone();
    missing[1] = Value::Null;
    let lists = [
        times(["22:00:00", "22:00:03", "22:09:59"]),
        times(["22:00:00", "22:00:00", "22:00:00"]),
        times(["22:00:00", "22:20:00", "22:10:00"]),
        times(["22:10:00", "22:00:03", "22:20:00"]),
        unread,
        missing,
    ];
    for at in lists {
        assert_eq!(
            cut_suites(json!(true), &at, None),
            Commit::Unknown,
            "{at:?}"
        );
    }
}
