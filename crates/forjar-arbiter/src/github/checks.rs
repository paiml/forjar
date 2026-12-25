//! What the checks of one commit say. What is in doubt is never green.

use crate::arbiter::unix_time;
use provable_contracts_macros::contract;
use serde_json::Value;

/// The job named for a failure that GitHub counted and that is past the checks read.
const UNREAD: &str = "(failed check not read)";
/// The job named for a push run that failed and has no check, as when its file is broken.
const NO_CHECK: &str = "(failed run without a check)";
/// How long a cut list of suites must go on past its first one to still count.
const SPAN_S: u64 = 600;

/// What one check says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    Passed,
    Failed,
    Unfinished,
    /// Skipped by its own condition, or neutral: it counts neither way.
    Aside,
    Unknown,
}

/// What the checks of one commit say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Commit {
    /// A check failed; `running` when others are not finished.
    Red {
        /// The names of the failed checks, as GitHub gives them.
        jobs: Vec<String>,
        /// Whether a check is not finished.
        running: bool,
    },
    /// Every check that judged passed, and one did.
    Green,
    /// Not finished, and nothing has failed.
    Running,
    /// No judgement can be read.
    Unknown,
}

impl Commit {
    /// Red or green; `None` for a commit that says neither.
    pub fn red(&self) -> Option<bool> {
        match self {
            Self::Red { .. } => Some(true),
            Self::Green => Some(false),
            Self::Running | Self::Unknown => None,
        }
    }
}

/// A status has a `state`; a check run a `status` and, once completed, a `conclusion`.
fn check(node: &Value) -> Check {
    if let Some(state) = node["state"].as_str() {
        return match state {
            "SUCCESS" => Check::Passed,
            "FAILURE" | "ERROR" => Check::Failed,
            "PENDING" | "EXPECTED" => Check::Unfinished,
            _ => Check::Unknown,
        };
    }
    match (node["status"].as_str(), node["conclusion"].as_str()) {
        (Some("COMPLETED"), Some(conclusion)) => concluded(conclusion),
        (Some("COMPLETED") | None, _) => Check::Unknown,
        (Some(_), _) => Check::Unfinished,
    }
}

fn concluded(conclusion: &str) -> Check {
    match conclusion {
        "SUCCESS" => Check::Passed,
        "FAILURE" | "TIMED_OUT" | "STARTUP_FAILURE" | "ACTION_REQUIRED" => Check::Failed,
        "SKIPPED" | "NEUTRAL" => Check::Aside,
        // Cancelled and stale runs judged nothing.
        _ => Check::Unknown,
    }
}

fn job(node: &Value) -> &str {
    let name = node["name"].as_str().or_else(|| node["context"].as_str());
    name.unwrap_or("(unnamed)")
}

/// One suite of the commit: only the runs that a push started say something of it.
fn pushed(suite: &Value) -> Check {
    let run = &suite["workflowRun"];
    match run["event"].as_str() {
        Some("push") => check(suite),
        Some(_) => Check::Aside,
        // A suite of another app has no run, and stays queued for ever.
        None if suite.get("workflowRun").is_some_and(Value::is_null) => Check::Aside,
        None => Check::Unknown,
    }
}

/// Whether a cut list still holds the runs of the push that made the commit: its suites are in
/// the order of time and go on for [`SPAN_S`] past the first.
fn spans(nodes: &[Value]) -> bool {
    let made = |suite: &Value| suite["createdAt"].as_str().and_then(unix_time);
    let Some(times) = nodes.iter().map(made).collect::<Option<Vec<u64>>>() else {
        return false;
    };
    let long = |(first, last): (&u64, &u64)| *last >= first + SPAN_S;
    times.is_sorted() && times.first().zip(times.last()).is_some_and(long)
}

/// The push runs of a commit, and whether the list of its suites counts as whole. A run that
/// waits, was replaced or could not start has no check, so only its suite shows it.
fn push_runs(node: &Value) -> (Vec<Check>, bool) {
    let suites = &node["checkSuites"];
    let Some(nodes) = suites["nodes"].as_array() else {
        return (Vec::new(), false);
    };
    // Scheduled runs add suites to a quiet main, long after those of its push.
    let more = &suites["pageInfo"]["hasNextPage"];
    let whole = *more == false || (*more == true && spans(nodes));
    (nodes.iter().map(pushed).collect(), whole)
}

/// The push runs that were cancelled, by the number of their suite.
fn cancelled(node: &Value) -> Vec<u64> {
    let suites = node["checkSuites"]["nodes"]
        .as_array()
        .into_iter()
        .flatten();
    suites
        .filter(|s| s["workflowRun"]["event"] == "push" && s["conclusion"] == "CANCELLED")
        .filter_map(|s| s["databaseId"].as_u64())
        .collect()
}

/// `checks` without the failures of a cancelled push run that began and ended after its last
/// cancelled check: a job that sums up stopped jobs does, and judged nothing. One check can be cut
/// off early, as by its own time limit, while the run goes on: a failure between two, or of a check
/// that was already running, is real. Where a suite or a time is missing, the failure stays.
fn unreplaced(node: &Value, nodes: &[Value], checks: Vec<Check>) -> Vec<Check> {
    let runs = cancelled(node);
    let suite = |c: &Value| c["checkSuite"]["databaseId"].as_u64();
    let time = |c: &Value, key: &str| c[key].as_str().and_then(unix_time);
    let ended = |c: &Value| time(c, "completedAt");
    let stopped = |id: u64| {
        let of_run = nodes.iter().filter(|c| suite(c) == Some(id));
        let cancelled = of_run.filter(|c| c["conclusion"] == "CANCELLED");
        // One without a time may be the last one, and then there is none.
        let ends = cancelled.map(ended).collect::<Option<Vec<u64>>>()?;
        ends.into_iter().max()
    };
    let late = |c: &Value| {
        let stop = suite(c).filter(|id| runs.contains(id)).and_then(stopped);
        let ran = time(c, "startedAt").zip(ended(c));
        stop.zip(ran)
            .is_some_and(|(stop, (start, end))| start >= stop && end > stop)
    };
    let judged = |(node, got)| match got {
        Check::Failed if late(node) => Check::Unknown,
        _ => got,
    };
    nodes.iter().zip(checks).map(judged).collect()
}

/// The names a red commit is told by, none for one that is not red: the failed checks; else a
/// failure that GitHub counted past the checks read (`cut`); else a run that failed.
fn failures(nodes: &[Value], checks: &[Check], cut: bool, runs: &[Check]) -> Vec<String> {
    let failed = nodes.iter().zip(checks).filter(|c| *c.1 == Check::Failed);
    let jobs: Vec<String> = failed.map(|c| job(c.0).to_string()).collect();
    if !jobs.is_empty() {
        jobs
    } else if cut {
        vec![UNREAD.to_string()]
    } else if runs.contains(&Check::Failed) {
        vec![NO_CHECK.to_string()]
    } else {
        jobs
    }
}

/// Whether a check, a push run or GitHub's own sum is still open. The sum stays open while a
/// required check has not reported.
fn going(checks: &[Check], runs: &[Check], sum: &str) -> bool {
    checks.contains(&Check::Unfinished)
        || runs.contains(&Check::Unfinished)
        || ["PENDING", "EXPECTED"].contains(&sum)
}

/// Green or unknown, of a commit that is neither red nor running. `whole`: both lists are.
fn settled(checks: &[Check], runs: &[Check], whole: bool, sum: &str) -> Commit {
    let passed = checks.contains(&Check::Passed) && !checks.contains(&Check::Unknown);
    // Only a sum that says so is green: a missing or unknown word is not.
    if whole && passed && !runs.contains(&Check::Unknown) && sum == "SUCCESS" {
        Commit::Green
    } else {
        Commit::Unknown
    }
}

/// What the checks of one commit of an answer say, and its push runs. A failure is red at once,
/// unless its check began and ended after every cancelled check of its cancelled push run.
#[contract("live-board-v1", equation = "github_checks")]
pub fn judge(node: &Value) -> Commit {
    let rollup = &node["statusCheckRollup"];
    let Some(nodes) = rollup["contexts"]["nodes"].as_array() else {
        return Commit::Unknown;
    };
    let whole = rollup["contexts"]["pageInfo"]["hasNextPage"] == false;
    let mut checks = nodes.iter().map(check).collect();
    // In a cut list a later cancelled check may be unread.
    if whole {
        checks = unreplaced(node, nodes, checks);
    }
    let (runs, listed) = push_runs(node);
    let sum = rollup["state"].as_str().unwrap_or("");
    let running = going(&checks, &runs, sum);
    // A counted failure in a cut list is past the cut: red. In a whole list without one it is
    // from a cancelled or stale run, which judged nothing.
    let cut = !whole && ["FAILURE", "ERROR"].contains(&sum);
    let jobs = failures(nodes, &checks, cut, &runs);
    if !jobs.is_empty() {
        return Commit::Red { jobs, running };
    }
    if running {
        return Commit::Running;
    }
    settled(&checks, &runs, whole && listed, sum)
}
