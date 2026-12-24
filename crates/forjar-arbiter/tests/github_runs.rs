//! The full-run workflow of one repository: the argument that names it, the runs that count,
//! and the job of them. Every name is invented.

use forjar_arbiter::github::{last_run, repo, repos, Found, Judged, Repo, Workflow};
use serde_json::{json, Value};
use std::cell::RefCell;

/// When the runs ended: 2023-11-14T21:13:20Z.
const ENDED: u64 = 1_699_996_400;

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

    fn ask(&self, args: &[String]) -> Option<String> {
        self.calls.borrow_mut().push(args.join(" "));
        let path: Vec<&str> = args[3].split('/').collect();
        match path[4] {
            "workflows" => Some(json!({ "runs": self.runs }).to_string()),
            _ => (self.jobs)(path[5].parse().expect("a number")).map(|j| j.to_string()),
        }
    }

    fn read(&self, spec: &str) -> Option<Found> {
        let repo = named(&[spec]).expect("a good name").remove(0);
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

/// Run `id` passed or failed at `ended`, with nothing newer that is not judged.
fn judged(id: u64, red: bool, ended: u64) -> Judged {
    Judged {
        red,
        running: false,
        unjudged: false,
        sha: format!("sha-{id}"),
        ended,
    }
}

fn green(id: u64) -> Option<Found> {
    Some(Found::Judged(judged(id, false, ENDED)))
}

const ONE: &str = "demo-org/demo-a=full.yml";
const JOB: &str = "demo-org/demo-a=full.yml#all tests";

fn no_jobs(_: u64) -> Option<Value> {
    None
}

#[test]
fn only_pushed_scheduled_and_started_runs_of_the_default_branch_count() {
    let runs = vec![
        run(1, "pull_request", "completed", json!("failure")),
        run(2, "workflow_run", "completed", json!("failure")),
        run(3, "schedule", "completed", json!("success")),
        pushed(4, "failure"),
    ];
    let hub = Hub::new(runs, no_jobs);
    assert_eq!(hub.read(ONE), green(3));
    let runs = "repos/demo-org/demo-a/actions/workflows/full.yml/runs";
    assert_eq!(hub.calls_with(runs), 1);
    assert_eq!(hub.calls_with("-f branch=trunk -f per_page=20"), 1);
    for word in ["title", "author", "message"] {
        assert_eq!(hub.calls_with(word), 0, "{word}");
    }
    let dispatched = vec![run(5, "workflow_dispatch", "completed", json!("success"))];
    assert_eq!(Hub::new(dispatched, no_jobs).read(ONE), green(5));
    let none = Hub::new(vec![], no_jobs);
    assert_eq!(none.read(ONE), Some(Found::Nothing));
    assert_eq!(none.read("demo-org/demo-a"), None);
    assert_eq!(none.calls.borrow().len(), 1, "no call without a workflow");
}

#[test]
fn a_named_job_words_the_row_and_at_most_five_runs_are_looked_at() {
    let hub = Hub::new(
        (1..=8).map(|id| pushed(id, "failure")).collect(),
        |id| match id {
            1 => jobs(vec![job("all tests", "cancelled")]),
            2 => jobs(vec![job("other", "failure"), job("all tests", "success")]),
            _ => jobs(vec![job("all tests", "failure")]),
        },
    );
    // The job's own end, two hours before the call, and not the run's.
    let mut want = judged(2, false, ENDED - 3600);
    want.unjudged = true;
    assert_eq!(hub.read(JOB), Some(Found::Judged(want)));
    assert_eq!(hub.calls_with("/jobs"), 2, "stops at the first judged run");
    let never = Hub::new((1..=8).map(|id| pushed(id, "success")).collect(), |_| {
        jobs(vec![job("all tests", "cancelled")])
    });
    assert_eq!(never.read(JOB), Some(Found::Nothing));
    assert_eq!(never.calls_with("/jobs"), 5);
    // A jobs call that fails may hide a red one: the repository is not read.
    assert_eq!(
        Hub::new(vec![pushed(1, "success")], no_jobs).read(JOB),
        None
    );
}

#[test]
fn a_job_name_that_no_run_has_is_said_to_be_missing() {
    let two = vec![pushed(1, "success"), pushed(2, "success")];
    let hub = Hub::new(two, |_| jobs(vec![job("another", "success")]));
    assert_eq!(hub.read(JOB), Some(Found::NoJob(2)));
    // More jobs than are read: the job may be among the others.
    let cut = Hub::new(vec![pushed(1, "success")], |_| {
        Some(json!({"total": 101, "jobs": []}))
    });
    assert_eq!(cut.read(JOB), Some(Found::Nothing));
    // A run still going may not have listed it yet.
    let going = run(1, "push", "in_progress", Value::Null);
    let early = Hub::new(vec![going], |_| jobs(vec![]));
    assert_eq!(early.read(JOB), Some(Found::Nothing));
}
