//! FJ-SERVERLESS-001 M09: runtime span monitors and canary scenarios for merge-queue
//! contracts C-14 through C-18, tripping a repo-scoped andon on any seeded violation (§15 item 4).
//!
//! The monitor fails closed: missing evidence is never healthy. A repo is [`MqRepoStatus::Healthy`]
//! only when it has no open violation, its collector is not reported down, and a queue snapshot
//! (the C-17 reconciliation point) no older than the configured age has been observed. A repo the
//! monitor has never heard of is [`MqRepoStatus::NotMeasured`], which blocks merging exactly as a
//! halt does (§14: "collector down counts as not measured").
//!
//! Note: this module holds the pure in-memory span monitor and canary suite; durable andon
//! file persistence and merge-time halt enforcement live in the runtime/workflow adapter layer.

use super::mq_bisect::PrefixVerdict;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[path = "mq_canary_suite.rs"]
mod canary;
#[path = "mq_monitor_checks.rs"]
mod checks;
#[path = "mq_monitor_ledger.rs"]
mod ledger;

pub use canary::{run_mq_canary_suite, CanaryScenarioResult};

/// Evidence that a red batch was a flake: the re-run of that same batch commit and its verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlakeConfirmation {
    pub red_batch_sha: String,
    pub rerun_sha: String,
    pub rerun_verdict: PrefixVerdict,
}

/// Runtime OpenTelemetry span event observed from a merge-queue execution.
/// Every `at_unix_ms` is the time the queue controller made the transition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MqSpanEvent {
    /// C-15/C-17: a PR entered (or re-entered) its priority lane with this sequence number.
    PrEnqueued {
        repo: String,
        pr_number: u64,
        priority_hotfix: bool,
        enqueued_seq: u64,
        at_unix_ms: u64,
    },
    /// C-14: fast-forward push must land the exact tested merge commit SHA.
    MergePushed {
        repo: String,
        pr_number: u64,
        tested_sha: String,
        pushed_sha: String,
    },
    /// C-15: merge order must respect FIFO within each priority lane (both Hotfix and Normal).
    /// C-17: only an enqueued PR may merge, and only once.
    PrMerged {
        repo: String,
        pr_number: u64,
        priority_hotfix: bool,
        enqueued_seq: u64,
        at_unix_ms: u64,
    },
    /// C-17: a queued PR left the queue without merging; `reason` must be non-empty.
    PrEjected {
        repo: String,
        pr_number: u64,
        reason: String,
        at_unix_ms: u64,
    },
    /// C-16: red-batch bisect of the batch commit `batch_sha` must have a non-empty,
    /// duplicate-free batch; when a culprit is ejected it must belong to the batch and all
    /// non-ejected PRs must be requeued in FIFO order; `ejected_pr: None` is permitted only for a
    /// full-batch requeue whose `flake_confirmation` is a green re-run of `batch_sha` itself, and a
    /// confirmation is spent once.
    BisectCompleted {
        repo: String,
        batch_sha: String,
        batch_prs: Vec<u64>,
        ejected_pr: Option<u64>,
        requeued_prs: Vec<u64>,
        flake_confirmation: Option<FlakeConfirmation>,
    },
    /// C-18: every PR in a merged batch must still have the exact head SHA that was tested.
    BatchHeadCheck {
        repo: String,
        pr_number: u64,
        tested_head_sha: String,
        live_head_sha: String,
    },
    /// C-17 reconciliation: the PRs the queue holds at `at_unix_ms`. Every PR enqueued at or
    /// before that time and neither merged nor ejected must be listed (else it was lost), and no
    /// PR merged or ejected at or before that time may be listed. Also the monitor's heartbeat.
    QueueSnapshot {
        repo: String,
        queued_prs: Vec<u64>,
        at_unix_ms: u64,
    },
    /// The span collector for `repo` is down or dropping spans: the repo is not measured
    /// until a human clears it with a logged reason (§14).
    CollectorDown { repo: String, detail: String },
}

/// Recorded contract violation that tripped a repo-scoped merge-queue andon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MqViolation {
    pub contract_id: String,
    pub repo: String,
    pub detail: String,
}

impl fmt::Display for MqViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}: {}", self.contract_id, self.repo, self.detail)
    }
}

fn violation(contract_id: &str, repo: &str, detail: String) -> MqViolation {
    MqViolation {
        contract_id: contract_id.into(),
        repo: repo.to_owned(),
        detail,
    }
}

/// Merge-queue runtime status of one repo. Only `Healthy` lets the repo merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MqRepoStatus {
    Healthy,
    /// One or more contract violations are open; see [`MqContractMonitor::violations`].
    Halted,
    /// The monitor lacks the evidence to call the repo healthy; the string says which.
    NotMeasured(String),
}

/// Audit entry recorded when a human clears a repo-scoped andon (§15 item 4),
/// preserving the cleared violations and collector outage so evidence is never discarded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AndonClearRecord {
    pub repo: String,
    pub cleared_by: String,
    pub reason: String,
    pub cleared_violations: Vec<MqViolation>,
    pub cleared_collector_down: Option<String>,
    /// Wall-clock time of the clear; only a clean snapshot dated after it is new evidence.
    pub cleared_at_unix_ms: u64,
}

/// Typed error for clearing a repo-scoped andon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AndonClearError {
    EmptyActor,
    EmptyReason,
    NotHalted(String),
}

impl fmt::Display for AndonClearError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyActor => write!(f, "andon clear requires a non-empty actor"),
            Self::EmptyReason => write!(f, "andon clear requires a non-empty logged reason"),
            Self::NotHalted(repo) => write!(f, "repo '{repo}' has no andon to clear"),
        }
    }
}

impl std::error::Error for AndonClearError {}

/// Continuous runtime monitor for merge-queue contracts C-14..C-18.
/// Andon trips are scoped to the violating repository (§15 item 4).
#[derive(Debug, Clone)]
pub struct MqContractMonitor {
    max_snapshot_age_ms: u64,
    halted_repos: BTreeMap<String, Vec<MqViolation>>,
    collector_down: BTreeMap<String, String>,
    ledger: ledger::QueueLedger,
    /// Newest snapshot per repo that is freshness evidence; see [`Self::record_snapshot`].
    clean_snapshot_at: BTreeMap<String, u64>,
    /// Per repo, the time of the last andon clear: older snapshots are not evidence.
    evidence_floor: BTreeMap<String, u64>,
    spent_flake_shas: BTreeSet<(String, String)>,
    clear_log: Vec<AndonClearRecord>,
}

impl MqContractMonitor {
    /// A monitor that calls a repo healthy only while its newest clean queue snapshot is at
    /// most `max_snapshot_age_ms` old.
    pub fn new(max_snapshot_age_ms: u64) -> Self {
        Self {
            max_snapshot_age_ms,
            halted_repos: BTreeMap::new(),
            collector_down: BTreeMap::new(),
            ledger: ledger::QueueLedger::default(),
            clean_snapshot_at: BTreeMap::new(),
            evidence_floor: BTreeMap::new(),
            spent_flake_shas: BTreeSet::new(),
            clear_log: Vec::new(),
        }
    }

    /// Observe one span event; returns `Some(violation)` and halts that repo if a contract fails.
    pub fn observe(&mut self, event: &MqSpanEvent) -> Option<MqViolation> {
        let violation = match event {
            MqSpanEvent::MergePushed {
                repo,
                pr_number,
                tested_sha,
                pushed_sha,
            } => checks::check_c14(repo, *pr_number, tested_sha, pushed_sha),
            MqSpanEvent::BisectCompleted {
                repo,
                batch_sha,
                batch_prs,
                ejected_pr,
                requeued_prs,
                flake_confirmation,
            } => checks::check_c16(
                batch_sha,
                batch_prs,
                *ejected_pr,
                requeued_prs,
                flake_confirmation.as_ref(),
            )
            .map(|detail| violation("C-16", repo, detail))
            .or_else(|| self.spend_flake(repo, batch_sha, *ejected_pr)),
            MqSpanEvent::BatchHeadCheck {
                repo,
                pr_number,
                tested_head_sha,
                live_head_sha,
            } => checks::check_c18(repo, *pr_number, tested_head_sha, live_head_sha),
            MqSpanEvent::CollectorDown { repo, detail } => {
                self.collector_down.insert(repo.clone(), detail.clone());
                self.clean_snapshot_at.remove(repo);
                None
            }
            MqSpanEvent::QueueSnapshot {
                repo, at_unix_ms, ..
            } => {
                let found = self.ledger.observe(event);
                if found.is_none() {
                    self.record_snapshot(repo, *at_unix_ms);
                }
                found
            }
            queue_event => self.ledger.observe(queue_event),
        };
        if let Some(v) = &violation {
            self.halted_repos
                .entry(v.repo.clone())
                .or_default()
                .push(v.clone());
        }
        violation
    }

    /// The only path that advances freshness. A snapshot that reconciled cleanly counts, unless
    /// the collector is down (spans may be missing) or it is dated at or before the last clear.
    fn record_snapshot(&mut self, repo: &str, at: u64) {
        if self.collector_down.contains_key(repo) {
            return;
        }
        if self
            .evidence_floor
            .get(repo)
            .is_some_and(|&floor| at <= floor)
        {
            return;
        }
        let newest = self.clean_snapshot_at.entry(repo.to_owned()).or_insert(at);
        *newest = (*newest).max(at);
    }

    /// C-16: a flake confirmation (accepted shape-wise) permits one full-batch requeue of
    /// `batch_sha` in `repo`; replaying it trips.
    fn spend_flake(
        &mut self,
        repo: &str,
        batch_sha: &str,
        ejected_pr: Option<u64>,
    ) -> Option<MqViolation> {
        if ejected_pr.is_none()
            && !self
                .spent_flake_shas
                .insert((repo.to_owned(), batch_sha.to_owned()))
        {
            return Some(violation(
                "C-16",
                repo,
                format!("flake confirmation for batch '{batch_sha}' already spent on a requeue"),
            ));
        }
        None
    }

    /// Fail-closed status of `repo` at wall-clock time `now_unix_ms`.
    pub fn status(&self, repo: &str, now_unix_ms: u64) -> MqRepoStatus {
        if self.halted_repos.contains_key(repo) {
            return MqRepoStatus::Halted;
        }
        if let Some(detail) = self.collector_down.get(repo) {
            return MqRepoStatus::NotMeasured(format!("collector down: {detail}"));
        }
        let Some(&at) = self.clean_snapshot_at.get(repo) else {
            return MqRepoStatus::NotMeasured(
                "no clean queue snapshot observed since the last clear".into(),
            );
        };
        if at > now_unix_ms {
            return MqRepoStatus::NotMeasured(format!(
                "newest queue snapshot at {at} is dated after now {now_unix_ms}"
            ));
        }
        if now_unix_ms - at > self.max_snapshot_age_ms {
            return MqRepoStatus::NotMeasured(format!(
                "newest queue snapshot at {at} is older than {} ms at {now_unix_ms}",
                self.max_snapshot_age_ms
            ));
        }
        MqRepoStatus::Healthy
    }

    /// The only merge gate: true exactly when [`Self::status`] is `Healthy`.
    pub fn merge_allowed(&self, repo: &str, now_unix_ms: u64) -> bool {
        self.status(repo, now_unix_ms) == MqRepoStatus::Healthy
    }

    pub fn violations(&self, repo: &str) -> &[MqViolation] {
        self.halted_repos.get(repo).map_or(&[], Vec::as_slice)
    }

    pub fn clear_log(&self) -> &[AndonClearRecord] {
        &self.clear_log
    }

    /// Clear a repo-scoped andon (open violations and/or a collector outage) with a logged actor
    /// and reason, preserving what was cleared. Clearing never makes a repo healthy by itself:
    /// every earlier snapshot stops counting, and a clean one dated after `now_unix_ms` is needed.
    pub fn clear_andon(
        &mut self,
        repo: &str,
        actor: &str,
        reason: &str,
        now_unix_ms: u64,
    ) -> Result<(), AndonClearError> {
        if actor.trim().is_empty() {
            return Err(AndonClearError::EmptyActor);
        }
        if reason.trim().is_empty() {
            return Err(AndonClearError::EmptyReason);
        }
        if !self.halted_repos.contains_key(repo) && !self.collector_down.contains_key(repo) {
            return Err(AndonClearError::NotHalted(repo.to_owned()));
        }
        self.clear_log.push(AndonClearRecord {
            repo: repo.to_owned(),
            cleared_by: actor.trim().to_owned(),
            reason: reason.trim().to_owned(),
            cleared_violations: self.halted_repos.remove(repo).unwrap_or_default(),
            cleared_collector_down: self.collector_down.remove(repo),
            cleared_at_unix_ms: now_unix_ms,
        });
        self.clean_snapshot_at.remove(repo);
        let floor = self.evidence_floor.entry(repo.to_owned()).or_insert(0);
        *floor = (*floor).max(now_unix_ms);
        Ok(())
    }
}

#[cfg(test)]
#[path = "mq_monitors_canary_tests.rs"]
mod tests;
