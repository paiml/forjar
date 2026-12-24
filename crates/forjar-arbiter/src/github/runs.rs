//! The runs of the full-run workflow of one repository. A call that fails may hide a red run,
//! so it leaves the repository unread.

use super::{judged, outcome, Judged, Outcome, Repo, Run};
use crate::arbiter::unix_time;
use provable_contracts_macros::contract;
use serde_json::Value;

const RUNS: &str =
    "{runs: [.workflow_runs[] | {id, event, status, conclusion, head_sha, updated_at}]}";
const JOBS: &str =
    "{total: .total_count, jobs: [.jobs[] | {name, status, conclusion, completed_at}]}";
/// The events whose runs are of the branch itself.
const COUNTED: [&str; 3] = ["push", "schedule", "workflow_dispatch"];
/// The most runs whose jobs are asked for.
const LOOKED: usize = 5;

/// How GitHub is asked: the arguments of `gh`, and what it printed.
pub type Ask<'a> = &'a dyn Fn(&[String]) -> Option<String>;

/// The full-run workflow of a repository: its file and, if given, the one job that counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workflow {
    /// The name of the workflow's file.
    pub file: String,
    /// The whole name of the job.
    pub job: Option<String>,
}

/// `FILE` or `FILE#JOB`; the file is a plain name, as it becomes part of an address.
pub(super) fn workflow(text: &str) -> Result<Workflow, String> {
    let (file, job) = match text.split_once('#') {
        Some((file, job)) => (file, Some(job)),
        None => (text, None),
    };
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
    let named = !file.is_empty() && !file.starts_with('.') && file.bytes().all(plain);
    if !named || job == Some("") {
        return Err(format!("bad workflow: {text:?}; use FILE or FILE#JOB"));
    }
    let (file, job) = (file.to_string(), job.map(String::from));
    Ok(Workflow { file, job })
}

/// What the runs of one repository hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// A run passed or failed.
    Judged(Judged),
    /// No run did.
    Nothing,
    /// How many runs were looked at, none of which has a job of the name.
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

/// One run of the list, its outcome and end taken from `node`, the run itself or its job.
fn a_run(run: &Value, node: &Value, ended: &str) -> Run {
    Run {
        outcome: outcome(node),
        sha: run["head_sha"].as_str().unwrap_or("").to_string(),
        ended: node[ended].as_str().and_then(unix_time),
    }
}

/// The runs of `file` on `branch` that count, newest first.
fn counted(repo: &Repo, file: &str, branch: &str, ask: Ask) -> Option<Vec<Value>> {
    let (owner, name) = (&repo.owner, &repo.name);
    let path = format!("repos/{owner}/{name}/actions/workflows/{file}/runs");
    let fields = [format!("branch={branch}"), "per_page=20".to_string()];
    let answer = json(ask, &get(path, RUNS, &fields))?;
    let mut runs = answer["runs"].as_array()?.clone();
    runs.retain(|run| COUNTED.iter().any(|event| run["event"] == *event));
    Some(runs)
}

/// The job `name` of the newest runs, up to the first that passed or failed; `None` when a
/// call fails, as the run it asked about may be red.
fn by_job(repo: &Repo, name: &str, runs: &[Value], ask: Ask) -> Option<Found> {
    let (mut list, mut absent, mut finished) = (Vec::new(), true, false);
    for run in runs.iter().take(LOOKED) {
        let id = run["id"].as_u64()?;
        let path = format!("repos/{}/{}/actions/runs/{id}/jobs", repo.owner, repo.name);
        let answer = json(ask, &get(path, JOBS, &["per_page=100".to_string()]))?;
        let job = answer["jobs"]
            .as_array()?
            .iter()
            .find(|j| j["name"] == name);
        let entry = match job {
            Some(job) => a_run(run, job, "completed_at"),
            None => unlisted(run),
        };
        absent &= job.is_none() && answer["total"].as_u64() <= Some(100);
        finished |= outcome(run) != Outcome::Running;
        let done = matches!(entry.outcome, Outcome::Passed | Outcome::Failed);
        list.push(entry);
        if done {
            break;
        }
    }
    Some(match absent && finished {
        true => Found::NoJob(list.len()),
        false => judged(&list).map_or(Found::Nothing, Found::Judged),
    })
}

/// A run that does not list the job: one still going may yet, any other judged nothing of it.
fn unlisted(run: &Value) -> Run {
    let mut entry = a_run(run, run, "updated_at");
    if entry.outcome != Outcome::Running {
        entry.outcome = Outcome::Unjudged;
    }
    entry
}

/// What the runs of the workflow of `repo` on `branch` hold; `None` when it names no workflow
/// or a call failed.
#[contract("live-board-v1", equation = "full_runs")]
pub fn last_run(repo: &Repo, branch: &str, ask: Ask) -> Option<Found> {
    let workflow = repo.workflow()?;
    let runs = counted(repo, &workflow.file, branch, ask)?;
    if let Some(job) = &workflow.job {
        return by_job(repo, job, &runs, ask);
    }
    let list: Vec<Run> = runs.iter().map(|r| a_run(r, r, "updated_at")).collect();
    Some(judged(&list).map_or(Found::Nothing, Found::Judged))
}
