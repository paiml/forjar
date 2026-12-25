//! One round over all repositories: the default branch as GitHub names it, what each call
//! that fails takes with it, and the words. Every name is invented.

use forjar_arbiter::github::{full_runs, repos, Full, FullRead, Repo};
use serde_json::{json, Value};
use std::cell::RefCell;

/// When the calls are made: 2023-11-14T22:13:20Z.
const SENT: u64 = 1_700_000_000;
const ONE: &str = "demo-org/demo-a=full.yml#all tests";

fn named(specs: &[&str]) -> Vec<Repo> {
    repos(&specs.iter().map(|s| s.to_string()).collect::<Vec<_>>()).expect("good names")
}

/// The one job of a run, which succeeded.
fn jobs() -> Value {
    json!({"total": 1, "jobs": [{"name": "all tests", "status": "completed",
        "conclusion": "success", "completed_at": "2023-11-14T21:13:20Z"}]})
}

/// One run that ended an hour before the call, on the commit `sha-ID`.
fn run(id: u64, event: &str, status: &str, conclusion: Value) -> Value {
    json!({"id": id, "event": event, "status": status, "conclusion": conclusion,
        "head_sha": format!("sha-{id}"), "updated_at": "2023-11-14T21:13:20Z"})
}

fn pushed(id: u64, conclusion: &str) -> Value {
    run(id, "push", "completed", json!(conclusion))
}

/// An invented GitHub: one green run for every repository but `demo-b`, whose runs cannot be
/// read. The default branch is `trunk` and every commit is 4 behind its head.
#[derive(Default)]
struct Hub {
    calls: RefCell<Vec<String>>,
}

impl Hub {
    fn ask(&self, args: &[String]) -> Option<String> {
        let all = args.join(" ");
        self.calls.borrow_mut().push(all.clone());
        if all.contains("/jobs") {
            return Some(jobs().to_string());
        }
        if !all.starts_with("api graphql") {
            let runs = json!({"runs": [pushed(1, "success")]});
            return (!all.contains("/demo-b/")).then(|| runs.to_string());
        }
        let node = if all.contains("compare") {
            json!({"compare": {"behindBy": 4}})
        } else {
            json!({"name": "trunk"})
        };
        let data: serde_json::Map<String, Value> = (0..3)
            .map(|i| (format!("r{i}"), json!({"defaultBranchRef": node})))
            .collect();
        Some(json!({ "data": data }).to_string())
    }

    fn calls_with(&self, part: &str) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|c| c.contains(part))
            .count()
    }
}

fn green(behind: &str) -> FullRead {
    let said = format!("green, 1h 0m ago, {behind} behind");
    FullRead::Said(Full {
        red: Some(false),
        said,
    })
}

#[test]
fn a_round_asks_the_branch_then_its_runs_then_how_far_behind() {
    let hub = Hub::default();
    let got = full_runs(&named(&[ONE]), SENT, &|args| hub.ask(args));
    assert_eq!(got, [green("4")]);
    assert_eq!(hub.calls_with("defaultBranchRef { name }"), 1);
    assert_eq!(hub.calls_with("-f branch=trunk"), 1);
    assert_eq!(hub.calls_with("h0=sha-1"), 1);
}

#[test]
fn a_failed_call_for_one_repository_does_not_take_the_others() {
    let hub = Hub::default();
    let three = named(&[ONE, "demo-org/demo-b=full.yml#all tests", "demo-org/demo-c"]);
    let got = full_runs(&three, SENT, &|args| hub.ask(args));
    assert_eq!(got, [green("4"), FullRead::Unread, FullRead::Unread]);
    assert_eq!(
        hub.calls_with("demo-c"),
        0,
        "nothing to ask without a workflow"
    );
    let none = Hub::default();
    let got = full_runs(&named(&["demo-org/demo-a"]), SENT, &|args| none.ask(args));
    assert_eq!(got, [FullRead::Unread]);
    assert_eq!(none.calls.borrow().len(), 0);
}

#[test]
fn an_answer_that_is_not_one_reads_nothing() {
    let repos = named(&[ONE]);
    for text in ["", "{ half", r#"{"data": null}"#, r#"{"errors": [{}]}"#] {
        let got = full_runs(&repos, SENT, &|_| Some(text.to_string()));
        assert_eq!(got, [FullRead::Unread], "{text}");
    }
    // The commit cannot be compared: the words stay, the count of commits does not.
    let hub = Hub::default();
    let got = full_runs(&repos, SENT, &|args| {
        let compare = args.iter().any(|a| a.contains("compare"));
        hub.ask(args).filter(|_| !compare)
    });
    assert_eq!(got, [green("?")]);
}

#[test]
fn what_is_wrong_with_the_job_names_is_said_in_the_row() {
    let row = |spec: &str| {
        let hub = Hub::default();
        let got = full_runs(&named(&[spec]), SENT, &|args| hub.ask(args));
        assert_eq!(hub.calls_with("compare"), 0, "no run is judged");
        got
    };
    let said = |words: &str| {
        let said = words.to_string();
        [FullRead::Said(Full { red: None, said })]
    };
    let got = row("demo-org/demo-a=full.yml#no such job");
    assert_eq!(got, said("not measured: no job of that name in 1 runs"));
    let got = row("demo-org/demo-a=full.yml#all tests#doctests");
    assert_eq!(got, said("not measured: job missing in 1 runs"));
}

#[test]
fn runs_that_were_read_and_judged_nothing_are_not_an_unread_repository() {
    let hub = Hub::default();
    let skipped = json!({"runs": [run(1, "push", "completed", json!("skipped"))]});
    let got = full_runs(&named(&[ONE]), SENT, &|args| {
        let runs = args.iter().any(|a| a.contains("/workflows/"));
        hub.ask(args)
            .map(|answer| if runs { skipped.to_string() } else { answer })
    });
    assert_eq!(got, [FullRead::Nothing]);
    assert_eq!(hub.calls_with("compare"), 0, "no run is judged");
}
