//! The named jobs of a full-run workflow. The end of a run proves nothing by itself: a run that
//! found nothing new ends green with its test jobs skipped. Only what the named jobs say counts.

use super::{outcome, Outcome, Run};
use crate::arbiter::unix_time;
use provable_contracts_macros::contract;
use serde_json::Value;

/// The full-run workflow of a repository and the jobs of it that count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workflow {
    /// The name of the workflow's file.
    pub file: String,
    /// Whether only scheduled runs and runs started by hand count.
    pub clock: bool,
    /// The whole names of the jobs, at least one.
    pub jobs: Vec<String>,
}

/// `FILE[@clock]#JOB[#JOB...]`; the file is a plain name, as it becomes part of an address.
pub(super) fn workflow(text: &str) -> Result<Workflow, String> {
    let mut parts = text.split('#');
    let file = parts.next().unwrap_or_default();
    let (file, clock) = match file.strip_suffix("@clock") {
        Some(file) => (file, true),
        None => (file, false),
    };
    let jobs: Vec<String> = parts.map(String::from).collect();
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
    let named = !file.is_empty() && !file.starts_with('.') && file.bytes().all(plain);
    if !named || jobs.iter().any(String::is_empty) {
        return Err(format!(
            "bad workflow: {text:?}; use FILE[@clock]#JOB[#JOB...]"
        ));
    }
    if jobs.is_empty() {
        return Err(format!(
            "no job named in {text:?}: the end of a run alone proves nothing, use FILE#JOB"
        ));
    }
    let file = file.to_string();
    Ok(Workflow { file, clock, jobs })
}

/// Which of the named jobs a run has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Named {
    /// Whether it has any of them.
    pub found: bool,
    /// Whether it is finished, has jobs and lacks a named one.
    pub missing: bool,
}

fn time(job: &Value, key: &str) -> Option<u64> {
    job[key].as_str().and_then(unix_time)
}

fn ended(job: &Value) -> Option<u64> {
    time(job, "completed_at")
}

/// The jobs of a run that are asked for, in one page.
const JOBS_READ: usize = 100;

/// The latest end of a cancelled job of a cancelled `run`, named or not. `None` for a run that is
/// not cancelled, where a cancelled job has no time, and where [`JOBS_READ`] jobs are listed, as a
/// later one may be unread.
fn stopped(run: &Value, listed: &[Value]) -> Option<u64> {
    let cancelled = listed.iter().filter(|job| job["conclusion"] == "cancelled");
    let ends = cancelled.map(ended).collect::<Option<Vec<u64>>>()?;
    let whole = listed.len() < JOBS_READ && run["conclusion"] == "cancelled";
    ends.into_iter().max().filter(|_| whole)
}

/// What `job` says. A failure that began and ended after every cancelled job of its run is no
/// verdict, as of a job that sums up stopped ones. One job can be cut off early, as by its own time
/// limit, while the run goes on: a failure between two, or of a job that was already running, is
/// real; where a time is missing, the failure stays.
fn of_job(job: &Value, stop: Option<u64>) -> Outcome {
    let ran = time(job, "started_at").zip(ended(job));
    let late = stop
        .zip(ran)
        .is_some_and(|(stop, (start, end))| start >= stop && end > stop);
    match outcome(job) {
        Outcome::Failed if late => Outcome::Unjudged,
        said => said,
    }
}

/// What `run` says, by its `listed` jobs of the given `names`.
#[contract("live-board-v1", equation = "full_jobs")]
pub fn one_run(run: &Value, listed: &[Value], names: &[String]) -> (Run, Named) {
    // Two jobs of a run may have one name: each of them counts.
    let wanted = |job: &&Value| names.iter().any(|name| job["name"] == name.as_str());
    let found: Vec<&Value> = listed.iter().filter(wanted).collect();
    let stop = stopped(run, listed);
    let of: Vec<Outcome> = found.iter().map(|job| of_job(job, stop)).collect();
    let done = outcome(run) != Outcome::Running;
    let is_listed = |name: &String| listed.iter().any(|job| job["name"] == name.as_str());
    let lacks = !names.iter().all(is_listed);
    let going = of.contains(&Outcome::Running) || (lacks && !done);
    let again = !done && run["run_attempt"].as_u64().unwrap_or(1) > 1;
    let all = |want| !lacks && of.iter().all(|got| *got == want);
    let said = if of.contains(&Outcome::Failed) {
        Outcome::Failed
    } else if !going && all(Outcome::Passed) {
        Outcome::Passed
    } else if again {
        Outcome::Rerun
    } else if going {
        Outcome::Running
    } else if all(Outcome::Aside) {
        Outcome::Aside
    } else {
        Outcome::Unjudged
    };
    // With no name there is nothing that could have succeeded.
    let said = if names.is_empty() {
        Outcome::Unjudged
    } else {
        said
    };
    let run = Run {
        outcome: said,
        sha: run["head_sha"].as_str().unwrap_or("").to_string(),
        ended: found.iter().filter_map(|job| ended(job)).max(),
    };
    let named = Named {
        found: !found.is_empty(),
        missing: lacks && done && !listed.is_empty(),
    };
    (run, named)
}
