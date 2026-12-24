//! The full runs of one repository: which runs count, how many are looked at, and what their
//! named jobs make of them. Every name is invented; a higher number is a newer run.

use forjar_arbiter::github::{last_run, repos, worded, Found, Judged};
use serde_json::{json, Value};
use std::cell::RefCell;

/// When the runs ended: 2023-11-14T21:13:20Z.
const ENDED: u64 = 1_699_996_400;
const ONE: &str = "demo-org/demo-a=full.yml#all tests";
const CLOCK: &str = "demo-org/demo-a=full.yml@clock#all tests";

fn run(id: u64, event: &str, status: &str, conclusion: Value) -> Value {
    json!({"id": id, "event": event, "status": status, "conclusion": conclusion,
        "head_sha": format!("sha-{id}"), "updated_at": "2023-11-14T21:13:20Z"})
}

/// A pushed run that ended well, as a run does whose jobs were all skipped too.
fn pushed(id: u64) -> Value {
    run(id, "push", "completed", json!("success"))
}

fn job(name: &str, conclusion: &str) -> Value {
    json!({"name": name, "status": "completed", "conclusion": conclusion,
        "completed_at": "2023-11-14T21:13:20Z"})
}

fn jobs(list: Vec<Value>) -> Option<Value> {
    Some(json!({"total": list.len(), "jobs": list}))
}

fn all_tests(conclusion: &str) -> Option<Value> {
    jobs(vec![job("all tests", conclusion)])
}

/// An invented GitHub: the runs of the workflow, and the jobs of a run by its number.
struct Hub {
    runs: Vec<Value>,
    jobs: fn(u64) -> Option<Value>,
    calls: RefCell<Vec<String>>,
}

impl Hub {
    fn new(runs: Vec<Value>, jobs: fn(u64) -> Option<Value>) -> Self {
        let calls = RefCell::new(Vec::new());
        Self { runs, jobs, calls }
    }

    /// Like GitHub: the newest 20, of the asked event only when one is asked.
    fn ask(&self, args: &[String]) -> Option<String> {
        self.calls.borrow_mut().push(args.join(" "));
        let path: Vec<&str> = args[3].split('/').collect();
        if path[4] != "workflows" {
            return (self.jobs)(path[5].parse().expect("a number")).map(|j| j.to_string());
        }
        let event = args.iter().find_map(|a| a.strip_prefix("event="));
        let of = |run: &&Value| event.is_none_or(|event| run["event"] == event);
        let runs: Vec<&Value> = self.runs.iter().filter(of).take(20).collect();
        Some(json!({ "runs": runs }).to_string())
    }

    fn read(&self, spec: &str) -> Option<Found> {
        let repo = repos(&[spec.to_string()]).expect("a good name").remove(0);
        last_run(&repo, "trunk", &|args| self.ask(args))
    }

    fn calls_with(&self, part: &str) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|c| c.contains(part))
            .count()
    }
}

/// Run `id` passed or failed, with nothing newer that is not judged.
fn judged(id: u64, red: bool) -> Judged {
    Judged {
        red,
        running: false,
        unjudged: false,
        missing: false,
        sha: format!("sha-{id}"),
        ended: ENDED,
    }
}

fn found(id: u64, red: bool) -> Option<Found> {
    Some(Found::Judged(judged(id, red)))
}

fn passing(_: u64) -> Option<Value> {
    all_tests("success")
}

#[test]
fn only_pushed_scheduled_and_started_runs_of_the_default_branch_count() {
    let failed = |id, event| run(id, event, "completed", json!("failure"));
    let runs = vec![
        failed(9, "pull_request"),
        failed(8, "workflow_run"),
        run(7, "schedule", "completed", json!("success")),
        pushed(6),
    ];
    let hub = Hub::new(runs, passing);
    assert_eq!(hub.read(ONE), found(7, false));
    let runs = "repos/demo-org/demo-a/actions/workflows/full.yml/runs";
    assert_eq!(hub.calls_with(runs), 1);
    assert_eq!(hub.calls_with("-f branch=trunk -f per_page=20"), 1);
    assert_eq!(hub.calls_with("run_attempt"), 1);
    for word in ["title", "author", "message"] {
        assert_eq!(hub.calls_with(word), 0, "{word}");
    }
    let none = Hub::new(vec![], passing);
    assert_eq!(none.read(ONE), Some(Found::Nothing));
    assert_eq!(none.read("demo-org/demo-a"), None);
    assert_eq!(none.calls.borrow().len(), 1, "no call without a workflow");
}

#[test]
fn under_clock_no_push_run_counts_and_many_do_not_hide_the_last_one() {
    let mut runs: Vec<Value> = (75..100).rev().map(pushed).collect();
    runs.push(run(5, "schedule", "completed", json!("failure")));
    let jobs = |id: u64| all_tests(if id == 5 { "failure" } else { "success" });
    let hub = Hub::new(runs.clone(), jobs);
    assert_eq!(hub.read(CLOCK), found(5, true));
    assert_eq!(hub.calls_with("-f event=schedule"), 1);
    assert_eq!(hub.calls_with("-f event=workflow_dispatch"), 1);
    assert_eq!(Hub::new(runs, jobs).read(ONE), found(99, false));
    let both = vec![
        run(3, "workflow_dispatch", "completed", json!("success")),
        run(2, "schedule", "completed", json!("failure")),
    ];
    assert_eq!(Hub::new(both, passing).read(CLOCK), found(3, false));
}

#[test]
fn a_green_run_with_skipped_jobs_over_a_red_full_run_stays_red() {
    let runs: Vec<Value> = (1..=9).rev().map(pushed).collect();
    let hub = Hub::new(runs, |id| match id {
        1 => all_tests("failure"),
        _ => all_tests("skipped"),
    });
    assert_eq!(hub.read(ONE), found(1, true));
    assert_eq!(hub.calls_with("/jobs"), 9, "skipped runs use up no look");
}

#[test]
fn a_failed_run_that_is_run_again_does_not_bring_back_an_older_green() {
    let mut again = run(9, "push", "in_progress", Value::Null);
    again["run_attempt"] = json!(2);
    let hub = Hub::new(vec![again, pushed(8)], |id| match id {
        9 => jobs(vec![
            json!({"name": "all tests", "status": "in_progress", "conclusion": null}),
        ]),
        _ => all_tests("success"),
    });
    let mut want = judged(8, false);
    (want.running, want.unjudged) = (true, true);
    assert_eq!(hub.read(ONE), Some(Found::Judged(want.clone())));
    let said = worded(&want, Some(1), ENDED).said;
    assert!(said.starts_with("unclear, running: "), "{said}");
}

#[test]
fn a_named_job_words_the_row_and_at_most_five_runs_are_looked_at() {
    let hub = Hub::new(vec![pushed(9), pushed(8), pushed(7)], |id| match id {
        9 => all_tests("cancelled"),
        8 => all_tests("success"),
        _ => all_tests("failure"),
    });
    let mut want = judged(8, false);
    want.unjudged = true;
    assert_eq!(hub.read(ONE), Some(Found::Judged(want)));
    assert_eq!(hub.calls_with("/jobs"), 2, "stops at the first judged run");
    let cut: Vec<Value> = (1..=8).rev().map(pushed).collect();
    let never = Hub::new(cut, |_| all_tests("cancelled"));
    assert_eq!(never.read(ONE), Some(Found::Nothing));
    assert_eq!(never.calls_with("/jobs"), 5);
    // A jobs call that fails may hide a red one: the repository is not read.
    assert_eq!(Hub::new(vec![pushed(1)], |_| None).read(ONE), None);
    // A skipped run ran nothing, and one that could not start is red: neither is asked about.
    let ended = |id, how: &str| run(id, "push", "completed", json!(how));
    let runs = vec![ended(3, "skipped"), ended(2, "startup_failure")];
    let unstarted = Hub::new(runs, |_| None);
    assert_eq!(unstarted.read(ONE), found(2, true));
}

#[test]
fn a_job_name_that_no_run_has_is_said_to_be_missing() {
    let other = |_: u64| jobs(vec![job("another", "success")]);
    let hub = Hub::new(vec![pushed(2), pushed(1)], other);
    assert_eq!(hub.read(ONE), Some(Found::NoJob(2)));
    let half = Hub::new(vec![pushed(2), pushed(1)], passing);
    let two = "demo-org/demo-a=full.yml#all tests#doctests";
    assert_eq!(half.read(two), Some(Found::Missing(2)));
    // More jobs than are read: the job may be among the others.
    let cut = Hub::new(vec![pushed(1)], |_| {
        Some(json!({"total": 101, "jobs": [job("another", "success")]}))
    });
    assert_eq!(cut.read(ONE), Some(Found::Nothing));
    // A run still going may not have listed it yet.
    let going = run(1, "push", "in_progress", Value::Null);
    let early = Hub::new(vec![going], |_| jobs(vec![]));
    assert_eq!(early.read(ONE), Some(Found::Nothing));
}

#[test]
fn one_red_shard_is_red_and_one_cancelled_shard_is_not_green() {
    let spec = "demo-org/demo-a=full.yml#shard (1, 4)#shard (2, 4)#shard (3, 4)#shard (4, 4)";
    fn shards(last: &str) -> Option<Value> {
        let of = |n| job(&format!("shard ({n}, 4)"), "success");
        jobs(vec![of(1), of(2), of(3), job("shard (4, 4)", last)])
    }
    let read = |jobs: fn(u64) -> Option<Value>| Hub::new(vec![pushed(1)], jobs).read(spec);
    assert_eq!(read(|_| shards("success")), found(1, false));
    assert_eq!(read(|_| shards("failure")), found(1, true));
    assert_eq!(read(|_| shards("cancelled")), Some(Found::Nothing));
}

#[test]
fn a_cancelled_run_that_ran_no_job_is_passed_over() {
    let cancelled = |id| run(id, "push", "completed", json!("cancelled"));
    // A newer commit's run took its place before any job began: nothing is said by it.
    let runs: Vec<Value> = (3..=9).rev().map(cancelled).chain([pushed(2)]).collect();
    let hub = Hub::new(runs, |id| match id {
        2 => all_tests("success"),
        _ => jobs(vec![]),
    });
    assert_eq!(hub.read(ONE), found(2, false));
    // A list that cannot be read is not an empty one.
    let unread = Hub::new(vec![cancelled(3), pushed(2)], |_| None);
    assert_eq!(unread.read(ONE), None);
    // With any job, as one cut off at its time limit, it stays not judged.
    let cut = Hub::new(vec![cancelled(3), pushed(2)], |id| match id {
        3 => all_tests("cancelled"),
        _ => all_tests("success"),
    });
    let mut want = judged(2, false);
    want.unjudged = true;
    assert_eq!(cut.read(ONE), Some(Found::Judged(want.clone())));
    // And a run with no job that was not cancelled is not judged either.
    let empty = Hub::new(vec![pushed(3), pushed(2)], |id| match id {
        3 => jobs(vec![]),
        _ => all_tests("success"),
    });
    assert_eq!(empty.read(ONE), Some(Found::Judged(want)));
}
