//! What the checks of one commit say. What is in doubt is never green.

use provable_contracts_macros::contract;
use serde_json::Value;

/// The job named for a failure that GitHub counted and that is past the checks read.
const UNREAD: &str = "(failed check not read)";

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

/// What the checks of one commit of an answer say. A failure is red at once: waiting cannot
/// turn it green.
#[contract("live-board-v1", equation = "github_checks")]
pub fn judge(node: &Value) -> Commit {
    let rollup = &node["statusCheckRollup"];
    let Some(nodes) = rollup["contexts"]["nodes"].as_array() else {
        return Commit::Unknown;
    };
    let checks: Vec<Check> = nodes.iter().map(check).collect();
    let failed = nodes.iter().zip(&checks).filter(|c| *c.1 == Check::Failed);
    let jobs: Vec<String> = failed.map(|c| job(c.0).to_string()).collect();
    // GitHub's own sum stays open while a required check has not reported.
    let sum = rollup["state"].as_str().unwrap_or("");
    let running = checks.contains(&Check::Unfinished) || ["PENDING", "EXPECTED"].contains(&sum);
    if !jobs.is_empty() {
        return Commit::Red { jobs, running };
    }
    let whole = rollup["contexts"]["pageInfo"]["hasNextPage"] == false;
    // GitHub counted a failure and the list is cut short, so the failed check is past it: red,
    // whatever still runs. With the whole list read and no failed check in it, such a sum comes
    // from a cancelled or stale run, which judged nothing.
    if !whole && ["FAILURE", "ERROR"].contains(&sum) {
        let jobs = vec![UNREAD.to_string()];
        return Commit::Red { jobs, running };
    }
    if running {
        return Commit::Running;
    }
    let passed = checks.contains(&Check::Passed) && !checks.contains(&Check::Unknown);
    // Only a sum that says so is green: a missing or unknown word is not.
    if whole && passed && sum == "SUCCESS" {
        Commit::Green
    } else {
        Commit::Unknown
    }
}
