//! FJ-SERVERLESS-001 M09: runtime span monitors and canary scenarios for merge-queue
//! contracts C-14 through C-18, tripping a repo-scoped andon on any seeded violation (§15 item 4).
//!
//! Note: this module holds the pure in-memory span monitor and canary suite; durable andon
//! file persistence and merge-time halt enforcement live in the runtime/workflow adapter layer.

use super::mq_bisect::PrefixVerdict;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Evidence that a red batch was a flake: the re-run of that same batch commit and its verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlakeConfirmation {
    pub red_batch_sha: String,
    pub rerun_sha: String,
    pub rerun_verdict: PrefixVerdict,
}

impl FlakeConfirmation {
    /// A flake is confirmed only by a `Green` re-run of the exact commit that was red.
    /// `Red`, `Inconclusive`, another commit or an empty SHA confirm nothing.
    fn confirms_flake(&self) -> bool {
        !self.red_batch_sha.trim().is_empty()
            && self.red_batch_sha == self.rerun_sha
            && self.rerun_verdict == PrefixVerdict::Green
    }
}

/// Runtime OpenTelemetry span event observed from a merge-queue execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MqSpanEvent {
    /// C-14: fast-forward push must land the exact tested merge commit SHA.
    MergePushed {
        repo: String,
        pr_number: u64,
        tested_sha: String,
        pushed_sha: String,
    },
    /// C-15: merge order must respect FIFO within each priority lane (both Hotfix and Normal).
    /// C-17: no PR may be merged twice.
    PrMerged {
        repo: String,
        pr_number: u64,
        priority_hotfix: bool,
        enqueued_seq: u64,
    },
    /// C-16: red-batch bisect must have a non-empty, duplicate-free batch; when a culprit is
    /// ejected it must belong to the batch and all non-ejected PRs must be requeued in FIFO
    /// order; `ejected_pr: None` is permitted only for a flake-confirmed full-batch requeue
    /// (`requeued_prs == batch_prs` and `flake_confirmation` shows a green re-run).
    BisectCompleted {
        repo: String,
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
}

/// Recorded contract violation that tripped a repo-scoped merge-queue andon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// Audit entry recorded when a human clears a repo-scoped andon (§15 item 4),
/// preserving the cleared violations so evidence is never discarded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndonClearRecord {
    pub repo: String,
    pub cleared_by: String,
    pub reason: String,
    pub cleared_violations: Vec<MqViolation>,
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
            Self::NotHalted(repo) => write!(f, "repo '{repo}' is not currently halted"),
        }
    }
}

impl std::error::Error for AndonClearError {}

/// Continuous runtime monitor for merge-queue contracts C-14..C-18.
/// Andon trips are scoped to the violating repository (§15 item 4).
#[derive(Debug, Default, Clone)]
pub struct MqContractMonitor {
    halted_repos: BTreeMap<String, Vec<MqViolation>>,
    merged_prs: BTreeMap<String, BTreeSet<u64>>,
    last_lane_seq: BTreeMap<(String, bool), u64>,
    clear_log: Vec<AndonClearRecord>,
}

impl MqContractMonitor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Observe one span event; returns `Some(violation)` and halts that repo if a contract fails.
    pub fn observe(&mut self, event: &MqSpanEvent) -> Option<MqViolation> {
        let violation = match event {
            MqSpanEvent::MergePushed {
                repo,
                pr_number,
                tested_sha,
                pushed_sha,
            } => check_c14(repo, *pr_number, tested_sha, pushed_sha),
            MqSpanEvent::PrMerged {
                repo,
                pr_number,
                priority_hotfix,
                enqueued_seq,
            } => self.check_c15_c17(repo, *pr_number, *priority_hotfix, *enqueued_seq),
            MqSpanEvent::BisectCompleted {
                repo,
                batch_prs,
                ejected_pr,
                requeued_prs,
                flake_confirmation,
            } => check_c16(
                repo,
                batch_prs,
                *ejected_pr,
                requeued_prs,
                flake_confirmation.as_ref(),
            ),
            MqSpanEvent::BatchHeadCheck {
                repo,
                pr_number,
                tested_head_sha,
                live_head_sha,
            } => check_c18(repo, *pr_number, tested_head_sha, live_head_sha),
        };
        if let Some(v) = &violation {
            self.halted_repos
                .entry(v.repo.clone())
                .or_default()
                .push(v.clone());
        }
        violation
    }

    fn check_c15_c17(
        &mut self,
        repo: &str,
        pr_number: u64,
        priority_hotfix: bool,
        enqueued_seq: u64,
    ) -> Option<MqViolation> {
        let seen = self.merged_prs.entry(repo.to_owned()).or_default();
        if !seen.insert(pr_number) {
            return Some(MqViolation {
                contract_id: "C-17".into(),
                repo: repo.to_owned(),
                detail: format!("PR #{pr_number} merged more than once"),
            });
        }
        let lane_key = (repo.to_owned(), priority_hotfix);
        if let Some(&prev) = self.last_lane_seq.get(&lane_key) {
            if enqueued_seq <= prev {
                return Some(MqViolation {
                    contract_id: "C-15".into(),
                    repo: repo.to_owned(),
                    detail: format!(
                        "PR #{pr_number} seq {enqueued_seq} merged out of FIFO order after seq {prev}"
                    ),
                });
            }
        }
        self.last_lane_seq.insert(lane_key, enqueued_seq);
        None
    }

    pub fn is_repo_halted(&self, repo: &str) -> bool {
        self.halted_repos.contains_key(repo)
    }

    pub fn violations(&self, repo: &str) -> &[MqViolation] {
        self.halted_repos.get(repo).map_or(&[], Vec::as_slice)
    }

    pub fn clear_log(&self) -> &[AndonClearRecord] {
        &self.clear_log
    }

    /// Clear a repo-scoped andon with a logged actor and reason, preserving cleared violations.
    pub fn clear_andon(
        &mut self,
        repo: &str,
        actor: &str,
        reason: &str,
    ) -> Result<(), AndonClearError> {
        if actor.trim().is_empty() {
            return Err(AndonClearError::EmptyActor);
        }
        if reason.trim().is_empty() {
            return Err(AndonClearError::EmptyReason);
        }
        let Some(cleared_violations) = self.halted_repos.remove(repo) else {
            return Err(AndonClearError::NotHalted(repo.to_owned()));
        };
        self.clear_log.push(AndonClearRecord {
            repo: repo.to_owned(),
            cleared_by: actor.trim().to_owned(),
            reason: reason.trim().to_owned(),
            cleared_violations,
        });
        Ok(())
    }
}

fn check_c14(
    repo: &str,
    pr_number: u64,
    tested_sha: &str,
    pushed_sha: &str,
) -> Option<MqViolation> {
    if tested_sha.trim().is_empty() || tested_sha != pushed_sha {
        return Some(MqViolation {
            contract_id: "C-14".into(),
            repo: repo.to_owned(),
            detail: format!("PR #{pr_number} pushed SHA '{pushed_sha}' != tested '{tested_sha}'"),
        });
    }
    None
}

fn check_c16(
    repo: &str,
    batch_prs: &[u64],
    ejected_pr: Option<u64>,
    requeued_prs: &[u64],
    flake_confirmation: Option<&FlakeConfirmation>,
) -> Option<MqViolation> {
    if batch_prs.is_empty() {
        return Some(MqViolation {
            contract_id: "C-16".into(),
            repo: repo.to_owned(),
            detail: "bisect completed on empty batch".into(),
        });
    }
    let unique: BTreeSet<u64> = batch_prs.iter().copied().collect();
    if unique.len() != batch_prs.len() {
        return Some(MqViolation {
            contract_id: "C-16".into(),
            repo: repo.to_owned(),
            detail: format!("bisect batch contains duplicate PRs: {batch_prs:?}"),
        });
    }
    let expected_requeue: Vec<u64> = match ejected_pr {
        Some(culprit) => {
            if !unique.contains(&culprit) {
                return Some(MqViolation {
                    contract_id: "C-16".into(),
                    repo: repo.to_owned(),
                    detail: format!("bisect ejected PR #{culprit} not in batch {batch_prs:?}"),
                });
            }
            batch_prs
                .iter()
                .copied()
                .filter(|&p| p != culprit)
                .collect()
        }
        None => {
            if !flake_confirmation.is_some_and(FlakeConfirmation::confirms_flake) {
                return Some(MqViolation {
                    contract_id: "C-16".into(),
                    repo: repo.to_owned(),
                    detail: format!(
                        "bisect ejected no PR from {batch_prs:?} without a green re-run of the \
                         red commit: {flake_confirmation:?}"
                    ),
                });
            }
            batch_prs.to_vec()
        }
    };
    if requeued_prs != expected_requeue.as_slice() {
        return Some(MqViolation {
            contract_id: "C-16".into(),
            repo: repo.to_owned(),
            detail: format!(
                "bisect requeue {requeued_prs:?} != expected FIFO {expected_requeue:?}"
            ),
        });
    }
    None
}

fn check_c18(
    repo: &str,
    pr_number: u64,
    tested_head_sha: &str,
    live_head_sha: &str,
) -> Option<MqViolation> {
    if tested_head_sha.trim().is_empty() || tested_head_sha != live_head_sha {
        return Some(MqViolation {
            contract_id: "C-18".into(),
            repo: repo.to_owned(),
            detail: format!(
                "PR #{pr_number} head moved: tested '{tested_head_sha}' != live '{live_head_sha}'"
            ),
        });
    }
    None
}

/// Canary result for one contract scenario (M09).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanaryScenarioResult {
    pub contract_id: &'static str,
    pub tripped_andon: bool,
    pub other_repo_unaffected: bool,
}

/// Run seeded-violation canary scenarios for C-14 through C-18.
/// Interleaves clean sibling-repo events (with overlapping PR numbers and lower seqs)
/// to non-vacuously prove repo-scoped halting and per-repo state isolation.
pub fn run_mq_canary_suite() -> Vec<CanaryScenarioResult> {
    let target = "paiml/sandbox-mq";
    let sibling = "paiml/other-repo";
    let scenarios: &[(&str, Vec<MqSpanEvent>)] = &[
        (
            "C-14",
            vec![MqSpanEvent::MergePushed {
                repo: target.into(),
                pr_number: 1,
                tested_sha: "abc111".into(),
                pushed_sha: "def222".into(),
            }],
        ),
        (
            "C-15",
            vec![
                MqSpanEvent::PrMerged {
                    repo: target.into(),
                    pr_number: 3,
                    priority_hotfix: false,
                    enqueued_seq: 5,
                },
                MqSpanEvent::PrMerged {
                    repo: target.into(),
                    pr_number: 4,
                    priority_hotfix: false,
                    enqueued_seq: 2,
                },
            ],
        ),
        (
            "C-16",
            vec![MqSpanEvent::BisectCompleted {
                repo: target.into(),
                batch_prs: vec![10, 20, 30],
                ejected_pr: Some(20),
                requeued_prs: vec![30, 10],
                flake_confirmation: None,
            }],
        ),
        // C-16: full-batch requeue with no culprit and no flake confirmation
        (
            "C-16",
            vec![MqSpanEvent::BisectCompleted {
                repo: target.into(),
                batch_prs: vec![10, 20, 30],
                ejected_pr: None,
                requeued_prs: vec![10, 20, 30],
                flake_confirmation: None,
            }],
        ),
        (
            "C-17",
            vec![
                MqSpanEvent::PrMerged {
                    repo: target.into(),
                    pr_number: 2,
                    priority_hotfix: false,
                    enqueued_seq: 1,
                },
                MqSpanEvent::PrMerged {
                    repo: target.into(),
                    pr_number: 2,
                    priority_hotfix: false,
                    enqueued_seq: 2,
                },
            ],
        ),
        (
            "C-18",
            vec![MqSpanEvent::BatchHeadCheck {
                repo: target.into(),
                pr_number: 5,
                tested_head_sha: "old-sha".into(),
                live_head_sha: "new-sha".into(),
            }],
        ),
    ];
    scenarios
        .iter()
        .map(|(cid, events)| {
            let mut mon = MqContractMonitor::new();
            for ev in events {
                mon.observe(ev);
            }
            // Interleave clean sibling events with same PR #2 and lower seq 0
            let sib_events = [
                MqSpanEvent::MergePushed {
                    repo: sibling.into(),
                    pr_number: 1,
                    tested_sha: "ok".into(),
                    pushed_sha: "ok".into(),
                },
                MqSpanEvent::PrMerged {
                    repo: sibling.into(),
                    pr_number: 2,
                    priority_hotfix: false,
                    enqueued_seq: 0,
                },
            ];
            let sib_clean = sib_events.iter().all(|e| mon.observe(e).is_none());
            let tripped = mon.is_repo_halted(target)
                && mon.violations(target).iter().any(|v| v.contract_id == *cid);
            CanaryScenarioResult {
                contract_id: cid,
                tripped_andon: tripped,
                other_repo_unaffected: sib_clean
                    && !mon.is_repo_halted(sibling)
                    && mon.violations(sibling).is_empty(),
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "mq_monitors_canary_tests.rs"]
mod tests;
