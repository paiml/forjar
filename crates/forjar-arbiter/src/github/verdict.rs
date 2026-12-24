//! What the runs of a full-run workflow say of one main: red, green or unclear, how long ago
//! and how far behind. What is in doubt is never green, and an old red stays red.

use super::duration;
use provable_contracts_macros::contract;
use serde_json::Value;

/// How long after its end a run still says something of today: a nightly run and two hours.
pub const OLD_S: u64 = 26 * 3600;

/// What one run, or one job of it, says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It ran and passed.
    Passed,
    /// It ran and failed.
    Failed,
    /// It is not finished.
    Running,
    /// It ended with no judgement: cancelled, also at a time limit, stale or not known.
    Unjudged,
    /// Skipped or neutral: it was no full run.
    Aside,
}

/// The outcome of a run or a job from its `status` and `conclusion`.
pub fn outcome(node: &Value) -> Outcome {
    match node["status"].as_str() {
        Some("completed") => concluded(node["conclusion"].as_str().unwrap_or("")),
        Some("queued" | "in_progress" | "waiting" | "pending" | "requested") => Outcome::Running,
        _ => Outcome::Unjudged,
    }
}

fn concluded(conclusion: &str) -> Outcome {
    match conclusion {
        "success" => Outcome::Passed,
        "failure" | "timed_out" | "startup_failure" | "action_required" => Outcome::Failed,
        "skipped" | "neutral" => Outcome::Aside,
        _ => Outcome::Unjudged,
    }
}

/// One run of the workflow.
#[derive(Debug, Clone)]
pub struct Run {
    /// What it says.
    pub outcome: Outcome,
    /// The commit it ran on.
    pub sha: String,
    /// When it ended, in seconds since 1970.
    pub ended: Option<u64>,
}

/// The newest run that passed or failed, and what is newer than it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    /// Whether it failed.
    pub red: bool,
    /// Whether a newer run is not finished.
    pub running: bool,
    /// Whether a newer run ended with no judgement.
    pub unjudged: bool,
    /// The commit it ran on.
    pub sha: String,
    /// When it ended.
    pub ended: u64,
}

/// The judged run of `runs`, newest first; `None` when none passed or failed, or the one that
/// did has no time.
pub fn judged(runs: &[Run]) -> Option<Judged> {
    let (mut running, mut unjudged) = (false, false);
    let run = runs.iter().find(|run| {
        running |= run.outcome == Outcome::Running;
        unjudged |= run.outcome == Outcome::Unjudged;
        matches!(run.outcome, Outcome::Passed | Outcome::Failed)
    })?;
    Some(Judged {
        red: run.outcome == Outcome::Failed,
        running,
        unjudged,
        sha: run.sha.clone(),
        ended: run.ended?,
    })
}

/// What the board says of one full run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Full {
    /// Red or green; `None` when it is unclear, too old to be green, or not found.
    pub red: Option<bool>,
    /// The words of the row.
    pub said: String,
}

/// The words for `run`, `behind` commits from the head of its branch, at `now`.
#[contract("live-board-v1", equation = "full_verdict")]
pub fn worded(run: &Judged, behind: Option<u64>, now: u64) -> Full {
    let age = now.saturating_sub(run.ended);
    let unclear = run.unjudged && !run.red;
    let behind = behind.map_or_else(|| "?".to_string(), |n| n.to_string());
    let when = format!("{} ago, {behind} behind", duration(age));
    let running = if run.running { ", running" } else { "" };
    let said = if unclear {
        format!("unclear{running}: newest not judged, green {when}")
    } else {
        let word = if run.red { "red" } else { "green" };
        let newer = if run.unjudged {
            ", newer unchecked"
        } else {
            ""
        };
        format!("{word}{running}{newer}, {when}")
    };
    let old = age > OLD_S;
    let said = if old { format!("old: {said}") } else { said };
    // An old red is still red; an old green says nothing of today.
    let red = (run.red || !(unclear || old)).then_some(run.red);
    Full { red, said }
}
