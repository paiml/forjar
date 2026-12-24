//! How the last full run of each repository is asked of GitHub: the argument that names the
//! workflow, the calls, and what one failed call takes with it. Every name is invented.

use forjar_arbiter::github::{full_runs, repo, repos, Full, FullRead, Repo, Workflow};
use serde_json::{json, Value};
use std::cell::RefCell;

/// When the calls are made: 2023-11-14T22:13:20Z.
const SENT: u64 = 1_700_000_000;

fn named(specs: &[&str]) -> Result<Vec<Repo>, String> {
    repos(&specs.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

#[test]
fn a_repository_may_name_its_full_workflow_and_one_job() {
    let got = named(&[
        "demo-org/demo-a",
        "demo-org/demo-b=full.yml",
        "demo-org/demo-c=full.yml#test (1, 4) # all",
    ])
    .expect("good names");
    let of = |i: usize| got[i].workflow().cloned();
    let file = "full.yml".to_string();
    assert_eq!(of(0), None);
    let want = Workflow {
        file: file.clone(),
        job: None,
    };
    assert_eq!(of(1), Some(want));
    let job = Some("test (1, 4) # all".to_string());
    assert_eq!(of(2), Some(Workflow { file, job }));
    for bad in [
        "demo-org/demo-a=",
        "demo-org/demo-a=#test",
        "demo-org/demo-a=full.yml#",
        "demo-org/demo-a=../full.yml",
        "demo-org/demo-a=.hidden",
        "demo-org/demo-a=a/b.yml",
        "demo-org/demo-a=full.yml?x=1",
        "demo-org=full.yml",
    ] {
        assert!(named(&[bad]).is_err(), "{bad}");
    }
    let twice = named(&["demo-org/demo-a", "demo-org/demo-a=full.yml"]);
    assert!(twice.is_err());
    // The commands that ask about one repository take no workflow.
    assert!(repo("demo-org/demo-a=full.yml").is_err());
}

/// One run that ended an hour before the call, on the commit `sha-ID`.
fn run(id: u64, event: &str, status: &str, conclusion: Value) -> Value {
    json!({"id": id, "event": event, "status": status, "conclusion": conclusion,
        "head_sha": format!("sha-{id}"), "updated_at": "2023-11-14T21:13:20Z"})
}

fn pushed(id: u64, conclusion: &str) -> Value {
    run(id, "push", "completed", json!(conclusion))
}

fn job(name: &str, conclusion: &str) -> Value {
    json!({"name": name, "status": "completed", "conclusion": conclusion,
        "completed_at": "2023-11-14T20:13:20Z"})
}

fn jobs(list: Vec<Value>) -> Option<Value> {
    Some(json!({"total": list.len(), "jobs": list}))
}

/// An invented GitHub: `runs` of a repository by its name, `jobs` of a run by its number.
/// Every commit is 4 behind the head of a branch named `trunk`.
struct Hub {
    runs: fn(&str) -> Option<Vec<Value>>,
    jobs: fn(u64) -> Option<Value>,
    calls: RefCell<Vec<String>>,
}

impl Hub {
    fn new(runs: fn(&str) -> Option<Vec<Value>>, jobs: fn(u64) -> Option<Value>) -> Self {
        let calls = RefCell::new(Vec::new());
        Self { runs, jobs, calls }
    }

    fn ask(&self, args: &[String]) -> Option<String> {
        let all = args.join(" ");
        self.calls.borrow_mut().push(all.clone());
        if all.starts_with("api graphql") {
            let node = if all.contains("compare") {
                json!({"compare": {"behindBy": 4}})
            } else {
                json!({"name": "trunk"})
            };
            let data: serde_json::Map<String, Value> = (0..3)
                .map(|i| (format!("r{i}"), json!({"defaultBranchRef": node})))
                .collect();
            return Some(json!({ "data": data }).to_string());
        }
        let path = args[3].split('/').collect::<Vec<_>>();
        match path[4] {
            "workflows" => (self.runs)(path[2]).map(|r| json!({ "runs": r }).to_string()),
            _ => (self.jobs)(path[5].parse().expect("a number")).map(|j| j.to_string()),
        }
    }

    fn read(&self, specs: &[&str]) -> Vec<FullRead> {
        let repos = named(specs).expect("good names");
        full_runs(&repos, SENT, &|args| self.ask(args))
    }

    fn calls_with(&self, part: &str) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|c| c.contains(part))
            .count()
    }
}

fn said(red: Option<bool>, words: &str) -> FullRead {
    let said = words.to_string();
    FullRead::Said(Full { red, said })
}

fn green() -> FullRead {
    said(Some(false), "green, 1h 0m ago, 4 behind")
}

const ONE: &str = "demo-org/demo-a=full.yml";
const JOB: &str = "demo-org/demo-a=full.yml#all tests";

fn no_jobs(_: u64) -> Option<Value> {
    None
}

#[test]
fn only_pushed_scheduled_and_started_runs_of_the_default_branch_count() {
    let hub = Hub::new(
        |_| {
            Some(vec![
                run(1, "pull_request", "completed", json!("failure")),
                run(2, "workflow_run", "completed", json!("failure")),
                run(3, "schedule", "completed", json!("success")),
                pushed(4, "failure"),
            ])
        },
        no_jobs,
    );
    assert_eq!(hub.read(&[ONE]), [green()]);
    // The branch is the one GitHub names, not a guess; its runs are asked for by name.
    let runs = "repos/demo-org/demo-a/actions/workflows/full.yml/runs";
    assert_eq!(hub.calls_with(runs), 1);
    assert_eq!(hub.calls_with("-f branch=trunk -f per_page=20"), 1);
    assert_eq!(hub.calls_with("h0=sha-3"), 1);
    for word in ["title", "author", "message"] {
        assert_eq!(hub.calls_with(word), 0, "{word}");
    }
    let dispatched = Hub::new(
        |_| {
            Some(vec![run(
                5,
                "workflow_dispatch",
                "completed",
                json!("success"),
            )])
        },
        no_jobs,
    );
    assert_eq!(dispatched.read(&[ONE]), [green()]);
}

#[test]
fn a_named_job_words_the_row_and_at_most_five_runs_are_looked_at() {
    let hub = Hub::new(
        |_| Some((1..=8).map(|id| pushed(id, "failure")).collect()),
        |id| match id {
            1 => jobs(vec![job("all tests", "cancelled")]),
            2 => jobs(vec![job("other", "failure"), job("all tests", "success")]),
            _ => jobs(vec![job("all tests", "failure")]),
        },
    );
    // The job's own end, two hours before the call, and not the run's.
    let want = "unclear: newest not judged, green 2h 0m ago, 4 behind";
    assert_eq!(hub.read(&[JOB]), [said(None, want)]);
    assert_eq!(hub.calls_with("/jobs"), 2, "stops at the first judged run");
    let never = Hub::new(
        |_| Some((1..=8).map(|id| pushed(id, "success")).collect()),
        |_| jobs(vec![job("all tests", "cancelled")]),
    );
    assert_eq!(never.read(&[JOB]), [FullRead::Nothing]);
    assert_eq!(never.calls_with("/jobs"), 5);
}

#[test]
fn a_job_name_that_no_run_has_is_said_to_be_missing() {
    let hub = Hub::new(
        |_| Some(vec![pushed(1, "success"), pushed(2, "success")]),
        |_| jobs(vec![job("another", "success")]),
    );
    let want = "not measured: no job of that name in 2 runs";
    assert_eq!(hub.read(&[JOB]), [said(None, want)]);
    // More jobs than are read: the job may be among the others.
    let cut = Hub::new(
        |_| Some(vec![pushed(1, "success")]),
        |_| Some(json!({"total": 101, "jobs": []})),
    );
    assert_eq!(cut.read(&[JOB]), [FullRead::Nothing]);
    // A run still going may not have listed it yet.
    let early = Hub::new(
        |_| Some(vec![run(1, "push", "in_progress", Value::Null)]),
        |_| jobs(vec![]),
    );
    assert_eq!(early.read(&[JOB]), [FullRead::Nothing]);
}

#[test]
fn a_failed_call_for_one_repository_does_not_take_the_others() {
    let hub = Hub::new(
        |name| (name != "demo-b").then(|| vec![pushed(1, "success")]),
        no_jobs,
    );
    let three = [ONE, "demo-org/demo-b=full.yml", "demo-org/demo-c"];
    let got = hub.read(&three);
    assert_eq!(got, [green(), FullRead::Unread, FullRead::Unread]);
    assert_eq!(
        hub.calls_with("demo-c"),
        0,
        "nothing to ask without a workflow"
    );
    // A jobs call that fails may hide a red one: the repository is not read.
    let jobless = Hub::new(|_| Some(vec![pushed(1, "success")]), no_jobs);
    assert_eq!(jobless.read(&[JOB]), [FullRead::Unread]);
    let none = Hub::new(|_| None, no_jobs);
    assert_eq!(none.read(&["demo-org/demo-a"]), [FullRead::Unread]);
    assert_eq!(none.calls.borrow().len(), 0);
}

#[test]
fn an_answer_that_is_not_one_reads_nothing() {
    let repos = named(&[ONE]).expect("good names");
    for text in ["", "{ half", r#"{"data": null}"#, r#"{"errors": [{}]}"#] {
        let got = full_runs(&repos, SENT, &|_| Some(text.to_string()));
        assert_eq!(got, [FullRead::Unread], "{text}");
    }
    // The commit cannot be compared: the words stay, the count of commits does not.
    let hub = Hub::new(|_| Some(vec![pushed(1, "success")]), no_jobs);
    let got = full_runs(&repos, SENT, &|args| {
        let compare = args.iter().any(|a| a.contains("compare"));
        hub.ask(args).filter(|_| !compare)
    });
    let want = "green, 1h 0m ago, ? behind";
    assert_eq!(got, [said(Some(false), want)]);
}
