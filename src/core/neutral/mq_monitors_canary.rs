//! FJ-SERVERLESS-001 M09: runtime span monitors and canary scenarios for merge-queue
//! contracts C-14 through C-18, tripping a repo-scoped andon on any seeded violation (§15 item 4).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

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
    /// C-15 / C-17: merge order must respect FIFO within a priority lane without duplicate merges.
    PrMerged {
        repo: String,
        pr_number: u64,
        priority_hotfix: bool,
        enqueued_seq: u64,
    },
    /// C-16: red-batch bisect must eject a member of the batch and preserve non-ejected FIFO order.
    BisectCompleted {
        repo: String,
        batch_prs: Vec<u64>,
        ejected_pr: Option<u64>,
        requeued_prs: Vec<u64>,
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

/// Audit entry recorded when a human clears a repo-scoped andon (§15 item 4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndonClearRecord {
    pub repo: String,
    pub cleared_by: String,
    pub reason: String,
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
            Self::EmptyActor => write!(f, "andon clear requires a non-empty human actor"),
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
    last_normal_seq: BTreeMap<String, u64>,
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
            } => check_c16(repo, batch_prs, *ejected_pr, requeued_prs),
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
                contract_id: "C-15".into(),
                repo: repo.to_owned(),
                detail: format!("PR #{pr_number} merged more than once"),
            });
        }
        if !priority_hotfix {
            let prev = self.last_normal_seq.get(repo).copied().unwrap_or(0);
            if enqueued_seq <= prev {
                return Some(MqViolation {
                    contract_id: "C-17".into(),
                    repo: repo.to_owned(),
                    detail: format!(
                        "PR #{pr_number} seq {enqueued_seq} merged out of FIFO order after seq {prev}"
                    ),
                });
            }
            self.last_normal_seq.insert(repo.to_owned(), enqueued_seq);
        }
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

    /// Clear a repo-scoped andon with a logged human actor and reason (§15 item 4).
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
        if self.halted_repos.remove(repo).is_none() {
            return Err(AndonClearError::NotHalted(repo.to_owned()));
        }
        self.clear_log.push(AndonClearRecord {
            repo: repo.to_owned(),
            cleared_by: actor.trim().to_owned(),
            reason: reason.trim().to_owned(),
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
) -> Option<MqViolation> {
    let expected_requeue: Vec<u64> = match ejected_pr {
        Some(culprit) => {
            if !batch_prs.contains(&culprit) {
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
        None => batch_prs.to_vec(),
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
/// Every scenario must trip the target repo's andon while leaving sibling repos unhalted.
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
            "C-16",
            vec![MqSpanEvent::BisectCompleted {
                repo: target.into(),
                batch_prs: vec![10, 20, 30],
                ejected_pr: Some(20),
                requeued_prs: vec![30, 10],
            }],
        ),
        (
            "C-17",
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
            let tripped = mon.is_repo_halted(target)
                && mon.violations(target).iter().any(|v| v.contract_id == *cid);
            CanaryScenarioResult {
                contract_id: cid,
                tripped_andon: tripped,
                other_repo_unaffected: !mon.is_repo_halted(sibling),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_violations_c14_to_c18_trip_repo_scoped_andon() {
        let results = run_mq_canary_suite();
        assert_eq!(results.len(), 5);
        for r in &results {
            assert!(r.tripped_andon, "{} failed to trip andon", r.contract_id);
            assert!(
                r.other_repo_unaffected,
                "{} leaked to sibling",
                r.contract_id
            );
        }
    }

    #[test]
    fn clean_spans_pass_and_human_clear_requires_actor_and_reason() {
        let mut mon = MqContractMonitor::new();
        let clean = [
            MqSpanEvent::MergePushed {
                repo: "paiml/forjar".into(),
                pr_number: 1,
                tested_sha: "sha1".into(),
                pushed_sha: "sha1".into(),
            },
            MqSpanEvent::PrMerged {
                repo: "paiml/forjar".into(),
                pr_number: 1,
                priority_hotfix: false,
                enqueued_seq: 1,
            },
            MqSpanEvent::PrMerged {
                repo: "paiml/forjar".into(),
                pr_number: 99,
                priority_hotfix: true,
                enqueued_seq: 0,
            },
            MqSpanEvent::BisectCompleted {
                repo: "paiml/forjar".into(),
                batch_prs: vec![10, 20, 30],
                ejected_pr: Some(20),
                requeued_prs: vec![10, 30],
            },
            MqSpanEvent::BatchHeadCheck {
                repo: "paiml/forjar".into(),
                pr_number: 1,
                tested_head_sha: "sha1".into(),
                live_head_sha: "sha1".into(),
            },
        ];
        for ev in &clean {
            assert!(mon.observe(ev).is_none());
        }
        assert!(!mon.is_repo_halted("paiml/forjar"));

        // Trip andon then verify human-only clear rules
        let v = mon
            .observe(&MqSpanEvent::MergePushed {
                repo: "paiml/forjar".into(),
                pr_number: 2,
                tested_sha: "a".into(),
                pushed_sha: "b".into(),
            })
            .expect("violation");
        assert!(!v.to_string().is_empty());
        assert!(mon.is_repo_halted("paiml/forjar"));
        assert_eq!(
            mon.clear_andon("paiml/forjar", "", "fixed"),
            Err(AndonClearError::EmptyActor)
        );
        assert_eq!(
            mon.clear_andon("paiml/forjar", "noahgift", "   "),
            Err(AndonClearError::EmptyReason)
        );
        assert_eq!(
            mon.clear_andon("paiml/other", "noahgift", "fixed"),
            Err(AndonClearError::NotHalted("paiml/other".into()))
        );
        mon.clear_andon("paiml/forjar", "noahgift", "reverted bad push")
            .expect("clear");
        assert!(!mon.is_repo_halted("paiml/forjar"));
        assert_eq!(mon.clear_log().len(), 1);
        for err in [
            AndonClearError::EmptyActor,
            AndonClearError::EmptyReason,
            AndonClearError::NotHalted("r".into()),
        ] {
            assert!(!err.to_string().is_empty());
        }
    }
}
