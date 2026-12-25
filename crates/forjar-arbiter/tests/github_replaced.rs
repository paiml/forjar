//! A push run that a newer push replaced is stopped job by job, and a job that sums up the
//! others then fails. Such a failure is no verdict; one from before the stop is. Every name is
//! invented.

use forjar_arbiter::github::{judge, mains, mains_args, repos, Commit};
use serde_json::{json, Value};

/// When the query is sent: 2023-11-14T22:13:20Z.
const SENT: u64 = 1_700_000_000;
/// The second in which the run of these tests is first stopped, and seconds around it.
const BEFORE: &str = "2023-11-14T21:34:20Z";
const STOP: &str = "2023-11-14T21:34:25Z";
const AFTER: &str = "2023-11-14T21:34:33Z";
const LATER: &str = "2023-11-14T21:34:43Z";
/// The suite of the replaced run.
const RUN: u64 = 7;

/// A finished check of the suite `of`, that began in the second it ended.
fn check(name: &str, conclusion: &str, at: &str, of: u64) -> Value {
    json!({"name": name, "status": "COMPLETED", "conclusion": conclusion,
        "startedAt": at, "completedAt": at, "checkSuite": {"databaseId": of}})
}

/// The suite `id` of a run that `event` started, ended with `conclusion`.
fn suite(id: u64, event: &str, conclusion: &str) -> Value {
    json!({"databaseId": id, "createdAt": "2023-11-14T21:00:00Z", "status": "COMPLETED",
        "conclusion": conclusion, "workflowRun": {"event": event}})
}

fn replaced_run() -> Value {
    suite(RUN, "push", "CANCELLED")
}

/// The jobs of a replaced run: five are stopped, then the two that sum them up fail.
fn stopped() -> Vec<Value> {
    let mut checks: Vec<Value> = ["policy", "provenance", "test", "lint", "security"]
        .iter()
        .map(|name| check(&format!("demo-{name}"), "CANCELLED", STOP, RUN))
        .collect();
    checks.push(check("demo / gate", "FAILURE", AFTER, RUN));
    checks.push(check("demo-gate", "FAILURE", LATER, RUN));
    checks
}

/// A commit with these checks and suites, both lists whole.
fn commit(checks: Vec<Value>, suites: Vec<Value>) -> Value {
    let sum = if checks.iter().any(|c| c["conclusion"] == "FAILURE") {
        "FAILURE"
    } else {
        "SUCCESS"
    };
    let list = |nodes| json!({"pageInfo": {"hasNextPage": false}, "nodes": nodes});
    json!({"statusCheckRollup": {"state": sum, "contexts": list(checks)},
        "checkSuites": list(suites)})
}

fn red(jobs: &[&str]) -> Commit {
    let jobs = jobs.iter().map(|j| j.to_string()).collect();
    Commit::Red {
        jobs,
        running: false,
    }
}

/// What a replaced run says after `change` to its checks.
fn said(change: impl FnOnce(&mut Vec<Value>)) -> Commit {
    let mut checks = stopped();
    change(&mut checks);
    judge(&commit(checks, vec![replaced_run()]))
}

const BOTH: [&str; 2] = ["demo / gate", "demo-gate"];

#[test]
fn a_failure_after_the_stop_of_a_replaced_run_is_no_verdict() {
    assert_eq!(said(|_| {}), Commit::Unknown);
    assert_eq!(
        said(|c| c[5]["conclusion"] = json!("TIMED_OUT")),
        Commit::Unknown
    );
}

#[test]
fn a_failure_before_the_stop_stays_red_and_is_the_only_one_named() {
    let got = said(|c| c.push(check("demo-build", "FAILURE", BEFORE, RUN)));
    assert_eq!(got, red(&["demo-build"]));
}

#[test]
fn a_failure_in_the_second_of_the_stop_stays_red() {
    // The order of the two is not known, and what may be real is not taken back.
    let got = said(|c| c[5]["completedAt"] = json!(STOP));
    assert_eq!(got, red(&["demo / gate"]));
}

#[test]
fn a_failure_of_a_check_that_began_before_the_stop_stays_red() {
    // One check ran into its own time limit, which GitHub also calls cancelled. Another was
    // already running, went on and failed: it sums up nothing.
    let got = said(|c| {
        c.truncate(1);
        c.push(check("demo-test", "FAILURE", LATER, RUN));
        c[1]["startedAt"] = json!(BEFORE);
    });
    assert_eq!(got, red(&["demo-test"]));
}

#[test]
fn a_check_that_began_in_the_second_of_the_stop_is_no_verdict() {
    let got = said(|c| c[5]["startedAt"] = json!(STOP));
    assert_eq!(got, Commit::Unknown);
}

#[test]
fn a_cut_list_of_checks_takes_no_failure_back() {
    // A later stopped check may be past the checks that were read.
    let mut cut = commit(stopped(), vec![replaced_run()]);
    cut["statusCheckRollup"]["contexts"]["pageInfo"]["hasNextPage"] = json!(true);
    assert_eq!(judge(&cut), red(&BOTH));
}

#[test]
fn the_last_stopped_check_counts_not_an_earlier_one() {
    // One check was stopped late: what ended before it, or with it, is not excused.
    let got = said(|c| c[0]["completedAt"] = json!(LATER));
    assert_eq!(got, red(&BOTH));
}

#[test]
fn a_failure_between_two_stopped_checks_stays_red() {
    // One check is cut off early and the run goes on: a later failure is real.
    let got = said(|c| {
        c.truncate(1);
        c[0]["completedAt"] = json!(BEFORE);
        c.push(check("demo-build", "FAILURE", AFTER, RUN));
        c.push(check("demo-test", "CANCELLED", LATER, RUN));
    });
    assert_eq!(got, red(&["demo-build"]));
}

#[test]
fn a_missing_time_leaves_the_failure_red() {
    for time in ["startedAt", "completedAt"] {
        let got = said(|c| c[5][time] = Value::Null);
        assert_eq!(got, red(&["demo / gate"]), "{time}");
    }
    let got = said(|c| {
        c[..5]
            .iter_mut()
            .for_each(|s| s["completedAt"] = Value::Null)
    });
    assert_eq!(got, red(&BOTH));
    // One stopped check without a time may be the last one.
    let got = said(|c| c[0]["completedAt"] = Value::Null);
    assert_eq!(got, red(&BOTH));
}

#[test]
fn a_failure_without_its_suite_stays_red() {
    let got = said(|c| c[5]["checkSuite"] = Value::Null);
    assert_eq!(got, red(&["demo / gate"]));
    // Its suite is past the suites that were read.
    let got = judge(&commit(stopped(), vec![]));
    assert_eq!(got, red(&BOTH));
    let status = json!({"context": "demo-status", "state": "FAILURE"});
    assert_eq!(said(|c| c.push(status)), red(&["demo-status"]));
}

#[test]
fn only_a_stopped_check_of_the_same_suite_counts() {
    let other = |c: &mut Vec<Value>| {
        c[..5]
            .iter_mut()
            .for_each(|s| s["checkSuite"] = json!({"databaseId": 8}))
    };
    let mut checks = stopped();
    other(&mut checks);
    let both = vec![replaced_run(), suite(8, "push", "CANCELLED")];
    assert_eq!(judge(&commit(checks, both)), red(&BOTH));
}

#[test]
fn only_a_cancelled_push_run_is_excused() {
    for (event, conclusion) in [("push", "FAILURE"), ("schedule", "CANCELLED")] {
        let got = judge(&commit(stopped(), vec![suite(RUN, event, conclusion)]));
        assert_eq!(got, red(&BOTH), "{event} {conclusion}");
    }
}

/// A commit of main, `ago` hours before the query.
fn made(oid: u64, ago: u64, mut commit: Value) -> Value {
    commit["oid"] = json!(format!("demo-{oid}"));
    commit["parents"] = json!({"nodes": [{"oid": format!("demo-{}", oid + 1)}]});
    let hour = 22 - ago;
    commit["committedDate"] = json!(format!("2023-11-14T{hour:02}:13:20Z"));
    commit
}

/// What is said of a main with the replaced run on top of one older commit.
fn main_over(top: Vec<Value>, older: &str) -> Option<String> {
    let below = commit(
        vec![check("demo-job", older, BEFORE, 1)],
        vec![suite(1, "push", older)],
    );
    let nodes = vec![
        made(0, 1, commit(top, vec![replaced_run()])),
        made(1, 2, below),
    ];
    let history = json!({"history": {"nodes": nodes}});
    let answer = json!({"data": {"r0": {"defaultBranchRef": {"target": history}}}});
    mains(&answer.to_string(), 1, SENT)
        .remove(0)
        .map(|m| m.said)
}

#[test]
fn a_replaced_run_leaves_an_older_green_unclear_and_an_older_red_red() {
    let got = main_over(stopped(), "SUCCESS");
    let want = "unclear: newest not judged, older green since over 2h 0m";
    assert_eq!(got.as_deref(), Some(want));
    let got = main_over(stopped(), "FAILURE");
    let want = "red, newer unchecked, over 2h 0m: demo-job";
    assert_eq!(got.as_deref(), Some(want));
}

#[test]
fn the_query_asks_when_each_check_ran_and_whose_it_is() {
    let one = repos(&["demo-org/demo-a".into()]).expect("names");
    let args = mains_args(&one);
    let query = args.last().expect("a query");
    for part in [
        "... on CheckRun { name status conclusion startedAt completedAt checkSuite { databaseId } }",
        "nodes { databaseId createdAt status conclusion workflowRun { event } }",
    ] {
        assert!(query.contains(part), "{part}: {query}");
    }
}
