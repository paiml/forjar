//! A full run that was cancelled is stopped job by job, and a job that sums up the others then
//! fails. Such a failure of a named job is no verdict; one from before the stop is. Every name is
//! invented.

use forjar_arbiter::github::{last_run, one_run, repos, worded, Found, Judged, Outcome};
use serde_json::{json, Value};

/// The second in which the run of these tests is first stopped, and seconds around it.
const BEFORE: &str = "2023-11-14T21:13:15Z";
const STOP: &str = "2023-11-14T21:13:20Z";
const AFTER: &str = "2023-11-14T21:13:28Z";
const LATER: &str = "2023-11-14T21:13:38Z";
/// 2023-11-14T22:13:20Z.
const NOW: u64 = 1_700_000_000;

/// A finished job, that began in the second it ended.
fn job(name: &str, conclusion: &str, at: &str) -> Value {
    json!({"name": name, "status": "completed", "conclusion": conclusion, "started_at": at,
        "completed_at": at})
}

/// The job that sums up, ended at `at`, and one stopped job that no one named.
fn summed(at: &str) -> Vec<Value> {
    vec![
        job("demo-shard", "cancelled", STOP),
        job("demo-gate", "failure", at),
    ]
}

fn run(conclusion: Value) -> Value {
    let status = if conclusion.is_null() {
        "in_progress"
    } else {
        "completed"
    };
    json!({"id": 9, "status": status, "conclusion": conclusion, "run_attempt": 1,
        "event": "push", "head_sha": "sha-9", "updated_at": LATER})
}

/// What `run` says of the named jobs, and whether one is missing.
fn said_of(run: &Value, listed: &[Value], names: &[&str]) -> (Outcome, bool) {
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    let (got, named) = one_run(run, listed, &names);
    (got.outcome, named.missing)
}

/// What a cancelled run says of `demo-gate`.
fn gate(listed: &[Value]) -> Outcome {
    said_of(&run(json!("cancelled")), listed, &["demo-gate"]).0
}

#[test]
fn a_named_failure_after_the_stop_of_a_cancelled_run_is_no_verdict() {
    assert_eq!(gate(&summed(AFTER)), Outcome::Unjudged);
    let mut slow = summed(AFTER);
    slow[1]["conclusion"] = json!("timed_out");
    assert_eq!(gate(&slow), Outcome::Unjudged);
}

#[test]
fn a_named_failure_before_the_stop_stays_red() {
    assert_eq!(gate(&summed(BEFORE)), Outcome::Failed);
}

#[test]
fn a_named_failure_in_the_second_of_the_stop_stays_red() {
    assert_eq!(gate(&summed(STOP)), Outcome::Failed);
}

#[test]
fn a_named_failure_of_a_job_that_began_before_the_stop_stays_red() {
    // One job ran into its own time limit, which GitHub also calls cancelled. The named one was
    // already running, went on and failed: it sums up nothing.
    let mut listed = summed(LATER);
    listed[1]["started_at"] = json!(BEFORE);
    assert_eq!(gate(&listed), Outcome::Failed);
}

#[test]
fn a_named_job_that_began_in_the_second_of_the_stop_is_no_verdict() {
    let mut listed = summed(AFTER);
    listed[1]["started_at"] = json!(STOP);
    assert_eq!(gate(&listed), Outcome::Unjudged);
}

#[test]
fn the_last_cancelled_job_counts_not_an_earlier_one() {
    // One job was stopped late: what ended before it is not excused.
    let mut listed = summed(AFTER);
    listed.insert(0, job("demo-slow", "cancelled", LATER));
    assert_eq!(gate(&listed), Outcome::Failed);
}

#[test]
fn a_named_failure_between_two_cancelled_jobs_stays_red() {
    // One job is cut off early and the run goes on: a later failure is real.
    let listed = vec![
        job("demo-early", "cancelled", BEFORE),
        job("demo-gate", "failure", AFTER),
        job("demo-slow", "cancelled", LATER),
    ];
    assert_eq!(gate(&listed), Outcome::Failed);
}

#[test]
fn a_list_of_a_hundred_jobs_keeps_its_failure() {
    // A later cancelled job may be past the jobs that are read.
    let mut listed = summed(AFTER);
    listed.resize(99, job("demo-other", "success", BEFORE));
    assert_eq!(gate(&listed), Outcome::Unjudged);
    listed.push(job("demo-other", "success", BEFORE));
    assert_eq!(gate(&listed), Outcome::Failed);
}

#[test]
fn a_named_failure_stays_red_where_a_time_is_missing() {
    for time in ["started_at", "completed_at"] {
        let mut listed = summed(AFTER);
        listed[1][time] = Value::Null;
        assert_eq!(gate(&listed), Outcome::Failed, "{time}");
    }
    let mut listed = summed(AFTER);
    listed[0]["completed_at"] = Value::Null;
    assert_eq!(gate(&listed), Outcome::Failed);
    // One cancelled job without a time may be the last one.
    let mut listed = summed(AFTER);
    listed.push(job("demo-slow", "cancelled", STOP));
    listed[2]["completed_at"] = Value::Null;
    assert_eq!(gate(&listed), Outcome::Failed);
}

#[test]
fn a_cancelled_run_without_a_cancelled_job_keeps_its_failure() {
    let listed = vec![
        job("demo-shard", "success", BEFORE),
        job("demo-gate", "failure", AFTER),
    ];
    assert_eq!(gate(&listed), Outcome::Failed);
}

#[test]
fn a_run_that_is_not_cancelled_keeps_its_failure() {
    // Run again and unfinished, a run has no conclusion.
    for conclusion in [json!("failure"), Value::Null] {
        let got = said_of(&run(conclusion.clone()), &summed(AFTER), &["demo-gate"]);
        assert_eq!(got.0, Outcome::Failed, "{conclusion}");
    }
}

#[test]
fn a_missing_job_is_still_told_of_a_cancelled_run() {
    let names = ["demo-gate", "demo-gone"];
    let got = said_of(&run(json!("cancelled")), &summed(AFTER), &names);
    assert_eq!(got, (Outcome::Unjudged, true));
}

/// What the runs hold when a cancelled one lies on an older one that ended `older`.
fn over(older: &'static str) -> Option<Found> {
    let spec = "demo-org/demo-a=full.yml#demo-gate".to_string();
    let repo = repos(&[spec]).expect("a good name").remove(0);
    let mut old = run(json!(older));
    old["id"] = json!(8);
    old["head_sha"] = json!("sha-8");
    let runs = json!({"runs": [run(json!("cancelled")), old]}).to_string();
    last_run(&repo, "trunk", &|args: &[String]| {
        if args[3].contains("/workflows/") {
            return Some(runs.clone());
        }
        let fields = "{name, status, conclusion, started_at, completed_at}";
        assert!(args.iter().any(|a| a.contains(fields)), "{args:?}");
        let listed = if args[3].contains("/runs/9/") {
            summed(AFTER)
        } else {
            vec![job("demo-gate", older, BEFORE)]
        };
        Some(json!({"total": listed.len(), "jobs": listed}).to_string())
    })
}

#[test]
fn the_look_goes_on_past_a_replaced_full_run() {
    for (older, red, row) in [
        (
            "success",
            false,
            "unclear: newest not judged, green 1h 0m ago, 0 behind",
        ),
        ("failure", true, "red, newer unchecked, 1h 0m ago, 0 behind"),
    ] {
        let Some(Found::Judged(got)) = over(older) else {
            panic!("no judged run below a {older} one")
        };
        let want = Judged {
            red,
            running: false,
            unjudged: true,
            missing: false,
            sha: "sha-8".to_string(),
            ended: 1_699_996_395,
        };
        assert_eq!(got, want, "{older}");
        assert_eq!(worded(&got, Some(0), NOW).said, row);
    }
}
