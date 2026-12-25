//! The runs of the full-run workflow of one repository, judged by their named jobs. A call that
//! fails may hide a red run, so it leaves the repository unread.

use super::{judged, one_run, Judged, Named, Outcome, Repo, Run, Workflow};
use crate::arbiter::unix_time;
use provable_contracts_macros::contract;
use serde_json::Value;
use std::cmp::Reverse;

const RUNS: &str = "{runs: [.workflow_runs[] | \
    {id, event, status, conclusion, run_attempt, head_sha, updated_at}]}";
const JOBS: &str = "{total: .total_count, jobs: [.jobs[] | \
    {name, status, conclusion, started_at, completed_at}]}";
/// The events whose runs are of the branch itself; under `@clock` all but the first.
const COUNTED: [&str; 3] = ["push", "schedule", "workflow_dispatch"];
/// The most runs of one repository.
const LISTED: usize = 20;
/// The most runs looked at that are not passed over.
const LOOKED: usize = 5;

/// How GitHub is asked: the arguments of `gh`, and what it printed.
pub type Ask<'a> = &'a dyn Fn(&[String]) -> Option<String>;

/// What the runs of one repository hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// A run passed or failed.
    Judged(Judged),
    /// No run did.
    Nothing,
    /// None did, and of the runs looked at some lack a named job.
    Missing(usize),
    /// None of the runs looked at has any of the named jobs.
    NoJob(usize),
}

/// The arguments of one REST read.
fn get(path: String, jq: &str, fields: &[String]) -> Vec<String> {
    let mut args = ["api", "--method", "GET", &path, "--jq", jq]
        .map(String::from)
        .to_vec();
    for field in fields {
        args.extend(["-f".to_string(), field.clone()]);
    }
    args
}

pub(super) fn json(ask: Ask, args: &[String]) -> Option<Value> {
    serde_json::from_str(&ask(args)?).ok()
}

/// The runs that count, newest first. Under `@clock` GitHub is asked for each event, so that
/// many pushes do not hide the last clock run.
fn counted(repo: &Repo, workflow: &Workflow, branch: &str, ask: Ask) -> Option<Vec<Value>> {
    let (owner, name, file) = (&repo.owner, &repo.name, &workflow.file);
    let path = format!("repos/{owner}/{name}/actions/workflows/{file}/runs");
    let events = &COUNTED[usize::from(workflow.clock)..];
    let asked: Vec<Option<&str>> = match workflow.clock {
        true => events.iter().copied().map(Some).collect(),
        false => vec![None],
    };
    let mut runs = Vec::new();
    for event in asked {
        let mut fields = vec![format!("branch={branch}"), format!("per_page={LISTED}")];
        fields.extend(event.map(|event| format!("event={event}")));
        let answer = json(ask, &get(path.clone(), RUNS, &fields))?;
        runs.extend(answer["runs"].as_array()?.iter().cloned());
    }
    runs.retain(|run| events.iter().any(|event| run["event"] == *event));
    runs.sort_by_key(|run| Reverse(run["id"].as_u64()));
    runs.truncate(LISTED);
    Some(runs)
}

/// What one run says by its jobs. A skipped run has run none, and one that could not start has
/// none to ask about. A cancelled one is asked: only an empty list shows that it ran nothing.
fn seen(repo: &Repo, run: &Value, names: &[String], ask: Ask) -> Option<(Run, Named)> {
    let as_a_whole = |outcome| {
        let run = Run {
            outcome,
            sha: run["head_sha"].as_str().unwrap_or("").to_string(),
            ended: run["updated_at"].as_str().and_then(unix_time),
        };
        let (found, missing) = (false, false);
        Some((run, Named { found, missing }))
    };
    match run["conclusion"].as_str() {
        Some("skipped") => return as_a_whole(Outcome::Aside),
        Some("startup_failure") => return as_a_whole(Outcome::Failed),
        _ => {}
    }
    let id = run["id"].as_u64()?;
    let path = format!("repos/{}/{}/actions/runs/{id}/jobs", repo.owner, repo.name);
    let answer = json(ask, &get(path, JOBS, &["per_page=100".to_string()]))?;
    // Cancelled before any job began, as when a newer run takes its place: it ran nothing.
    if run["conclusion"] == "cancelled" && answer["total"].as_u64() == Some(0) {
        return as_a_whole(Outcome::Aside);
    }
    let (run, mut named) = one_run(run, answer["jobs"].as_array()?, names);
    // A job past the ones read is not known to be missing.
    named.missing &= answer["total"].as_u64() <= Some(100);
    Some((run, named))
}

/// What the runs looked at hold.
fn held(looked: &[Run], found: bool, lacking: bool) -> Found {
    match judged(looked) {
        Some(run) => Found::Judged(Judged {
            missing: lacking,
            ..run
        }),
        None if !lacking => Found::Nothing,
        None if found => Found::Missing(looked.len()),
        None => Found::NoJob(looked.len()),
    }
}

/// What the runs of the workflow of `repo` on `branch` hold, to the first that passed or
/// failed; `None` when it names no workflow or a call failed.
#[contract("live-board-v1", equation = "full_runs")]
pub fn last_run(repo: &Repo, branch: &str, ask: Ask) -> Option<Found> {
    let workflow = repo.workflow()?;
    let (mut looked, mut spent) = (Vec::new(), 0);
    let (mut found, mut lacking) = (false, false);
    for run in &counted(repo, workflow, branch, ask)? {
        let (run, named) = seen(repo, run, &workflow.jobs, ask)?;
        found |= named.found;
        lacking |= named.missing;
        spent += usize::from(run.outcome != Outcome::Aside);
        let done = matches!(run.outcome, Outcome::Passed | Outcome::Failed);
        looked.push(run);
        if done || spent == LOOKED {
            break;
        }
    }
    Some(held(&looked, found, lacking))
}
