//! FJ-SERVERLESS-001 M03: merge queue state fold from webhook events, priority-then-FIFO
//! ordering, N22 hotfix-actor guard, and N23/C-25 quorum-receipt + `Pmat-Ticket:` entry gate.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Priority lane for a queued pull request (§13 decision 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MqPriority {
    Hotfix = 0,
    Normal = 1,
}

/// Quorum receipt metadata checked at merge-queue entry (N23 / C-25, §18).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuorumReceipt {
    pub reviewed_sha: String,
    pub lane_models: Vec<String>,
    pub author_model: String,
    pub waived: bool,
}

/// Pull request entry candidate submitted to the merge queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MqEntry {
    pub pr_number: u64,
    pub head_sha: String,
    pub priority: MqPriority,
    pub enqueued_seq: u64,
    pub pmat_ticket: Option<String>,
    pub receipt: Option<QuorumReceipt>,
}

/// Typed rejection / refusal reasons for merge-queue entry (N22 / N23 / C-25).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MqEntryError {
    MissingReceipt(u64),
    WaivedReceipt(u64),
    InsufficientLanes {
        pr: u64,
        lanes: usize,
    },
    AuthorModelInQuorum {
        pr: u64,
        model: String,
    },
    StaleReceiptSha {
        pr: u64,
        head: String,
        reviewed: String,
    },
    MissingPmatTicket(u64),
}

impl fmt::Display for MqEntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingReceipt(pr) => write!(f, "PR #{pr} missing prah-quorum receipt (N23)"),
            Self::WaivedReceipt(pr) => write!(f, "PR #{pr} has waived quorum receipt (N23)"),
            Self::InsufficientLanes { pr, lanes } => {
                write!(f, "PR #{pr} has {lanes} quorum lanes (< 3 required)")
            }
            Self::AuthorModelInQuorum { pr, model } => {
                write!(f, "PR #{pr} quorum includes author model '{model}'")
            }
            Self::StaleReceiptSha { pr, head, reviewed } => {
                write!(f, "PR #{pr} receipt SHA {reviewed} != head {head}")
            }
            Self::MissingPmatTicket(pr) => write!(f, "PR #{pr} missing Pmat-Ticket trailer (C-25)"),
        }
    }
}

impl std::error::Error for MqEntryError {}

/// Validate N23 / C-25 merge-queue entry predicate (same predicate as release gate E).
pub fn validate_entry_gate(entry: &MqEntry) -> Result<(), MqEntryError> {
    let valid_ticket = entry
        .pmat_ticket
        .as_deref()
        .map(str::trim)
        .is_some_and(|t| !t.is_empty());
    if !valid_ticket {
        return Err(MqEntryError::MissingPmatTicket(entry.pr_number));
    }
    let Some(r) = &entry.receipt else {
        return Err(MqEntryError::MissingReceipt(entry.pr_number));
    };
    if r.waived {
        return Err(MqEntryError::WaivedReceipt(entry.pr_number));
    }
    if r.lane_models.len() < 3 {
        return Err(MqEntryError::InsufficientLanes {
            pr: entry.pr_number,
            lanes: r.lane_models.len(),
        });
    }
    if r.lane_models.iter().any(|m| m == &r.author_model) {
        return Err(MqEntryError::AuthorModelInQuorum {
            pr: entry.pr_number,
            model: r.author_model.clone(),
        });
    }
    if r.reviewed_sha != entry.head_sha {
        return Err(MqEntryError::StaleReceiptSha {
            pr: entry.pr_number,
            head: entry.head_sha.clone(),
            reviewed: r.reviewed_sha.clone(),
        });
    }
    Ok(())
}

/// Webhook event folded into per-repository [`MergeQueueState`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MqEvent {
    Enqueue {
        entry: MqEntry,
        requested_hotfix_by: Option<String>,
    },
    Synchronize {
        pr_number: u64,
        new_head_sha: String,
    },
    Eject {
        pr_number: u64,
    },
    BasePushed {
        new_base_sha: String,
    },
}

/// Event-sourced per-repository merge queue state (§8.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeQueueState {
    pub repo: String,
    pub base_sha: String,
    pub hotfix_actors: BTreeSet<String>,
    pub hotfix_denials: Vec<(u64, String)>,
    pub batch_epoch: u64,
    entries: BTreeMap<u64, MqEntry>,
    next_seq: u64,
}

impl MergeQueueState {
    pub fn new(
        repo: impl Into<String>,
        base_sha: impl Into<String>,
        hotfix_actors: &[&str],
    ) -> Self {
        Self {
            repo: repo.into(),
            base_sha: base_sha.into(),
            hotfix_actors: hotfix_actors.iter().map(|s| (*s).to_owned()).collect(),
            hotfix_denials: Vec::new(),
            batch_epoch: 0,
            entries: BTreeMap::new(),
            next_seq: 1,
        }
    }

    /// Fold one webhook event into queue state (enforcing N22 hotfix actor & N23/C-25 entry gate).
    pub fn apply_event(&mut self, event: MqEvent) -> Result<(), MqEntryError> {
        match event {
            MqEvent::Enqueue {
                mut entry,
                requested_hotfix_by,
            } => {
                validate_entry_gate(&entry)?;
                entry.priority = match requested_hotfix_by {
                    Some(actor) if self.hotfix_actors.contains(&actor) => MqPriority::Hotfix,
                    Some(actor) => {
                        self.hotfix_denials.push((entry.pr_number, actor));
                        MqPriority::Normal
                    }
                    None => MqPriority::Normal,
                };
                if let Some(prev) = self.entries.get(&entry.pr_number) {
                    entry.enqueued_seq = prev.enqueued_seq;
                } else {
                    entry.enqueued_seq = self.next_seq;
                    self.next_seq += 1;
                }
                self.entries.insert(entry.pr_number, entry);
            }
            MqEvent::Synchronize {
                pr_number,
                new_head_sha,
            } => {
                if let Some(e) = self.entries.get(&pr_number) {
                    if e.head_sha != new_head_sha {
                        self.entries.remove(&pr_number);
                        self.batch_epoch += 1;
                    }
                }
            }
            MqEvent::Eject { pr_number } => {
                if self.entries.remove(&pr_number).is_some() {
                    self.batch_epoch += 1;
                }
            }
            MqEvent::BasePushed { new_base_sha } => {
                if self.base_sha != new_base_sha {
                    self.base_sha = new_base_sha;
                    self.batch_epoch += 1;
                }
            }
        }
        Ok(())
    }

    /// Return queued PRs ordered by `(priority, enqueued_seq)` (C-15 / C-17).
    pub fn ordered_queue(&self) -> Vec<&MqEntry> {
        let mut out: Vec<&MqEntry> = self.entries.values().collect();
        out.sort_by_key(|e| (e.priority, e.enqueued_seq));
        out
    }

    /// Take up to `batch_max` PRs in priority-then-FIFO order.
    pub fn form_batch(&self, batch_max: usize) -> Vec<&MqEntry> {
        self.ordered_queue().into_iter().take(batch_max).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{MqEntryError as E, MqPriority as P, *};

    fn good_entry(pr: u64, sha: &str) -> MqEntry {
        MqEntry {
            pr_number: pr,
            head_sha: sha.into(),
            priority: P::Normal,
            enqueued_seq: 0,
            pmat_ticket: Some("PMAT-1579".into()),
            receipt: Some(QuorumReceipt {
                reviewed_sha: sha.into(),
                lane_models: vec!["haiku".into(), "sonnet".into(), "opus".into()],
                author_model: "gemini-4-neon-medium".into(),
                waived: false,
            }),
        }
    }

    #[test]
    fn priority_fifo_hotfix_actor_n22_and_invalidation() {
        let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop", "noahgift"]);
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(10, "s10"),
            requested_hotfix_by: None,
        })
        .expect("e10");
        // Non-listed actor requesting hotfix is downgraded to Normal and logged (N22)
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(11, "s11"),
            requested_hotfix_by: Some("rogue-bot".into()),
        })
        .expect("e11");
        assert_eq!(mq.hotfix_denials, vec![(11, "rogue-bot".into())]);
        // Listed actor gets Hotfix priority ahead of #10 and #11
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(12, "s12"),
            requested_hotfix_by: Some("arbiter-cop".into()),
        })
        .expect("e12");
        let order: Vec<(u64, P)> = mq
            .form_batch(8)
            .into_iter()
            .map(|e| (e.pr_number, e.priority))
            .collect();
        assert_eq!(
            order,
            vec![(12, P::Hotfix), (10, P::Normal), (11, P::Normal)]
        );
        // Synchronize with new head ejects PR (stale receipt) and bumps batch_epoch (C-18)
        mq.apply_event(MqEvent::Synchronize {
            pr_number: 10,
            new_head_sha: "s10-new".into(),
        })
        .expect("sync");
        assert_eq!(mq.batch_epoch, 1);
        mq.apply_event(MqEvent::BasePushed {
            new_base_sha: "base1".into(),
        })
        .expect("base");
        assert_eq!((mq.base_sha.as_str(), mq.batch_epoch), ("base1", 2));
        mq.apply_event(MqEvent::Eject { pr_number: 11 })
            .expect("ej");
        assert_eq!(mq.ordered_queue().len(), 1);
    }

    #[test]
    fn entry_gate_n23_c25_rejects_every_invalid_case() {
        let mut no_t = good_entry(1, "s1");
        no_t.pmat_ticket = None;
        assert_eq!(validate_entry_gate(&no_t), Err(E::MissingPmatTicket(1)));
        let mut no_r = good_entry(2, "s2");
        no_r.receipt = None;
        assert_eq!(validate_entry_gate(&no_r), Err(E::MissingReceipt(2)));
        let mut waived = good_entry(3, "s3");
        waived.receipt.as_mut().expect("r").waived = true;
        assert_eq!(validate_entry_gate(&waived), Err(E::WaivedReceipt(3)));
        let mut two = good_entry(4, "s4");
        two.receipt.as_mut().expect("r").lane_models.pop();
        assert_eq!(
            validate_entry_gate(&two),
            Err(E::InsufficientLanes { pr: 4, lanes: 2 })
        );
        let mut self_rev = good_entry(5, "s5");
        self_rev.receipt.as_mut().expect("r").lane_models[0] = "gemini-4-neon-medium".into();
        assert!(matches!(
            validate_entry_gate(&self_rev),
            Err(E::AuthorModelInQuorum { pr: 5, .. })
        ));
        let mut stale = good_entry(6, "s6");
        stale.receipt.as_mut().expect("r").reviewed_sha = "old".into();
        assert!(matches!(
            validate_entry_gate(&stale),
            Err(E::StaleReceiptSha { pr: 6, .. })
        ));
        let errs = [
            E::MissingReceipt(1),
            E::WaivedReceipt(2),
            E::InsufficientLanes { pr: 3, lanes: 2 },
            E::AuthorModelInQuorum {
                pr: 4,
                model: "m".into(),
            },
            E::StaleReceiptSha {
                pr: 5,
                head: "a".into(),
                reviewed: "b".into(),
            },
            E::MissingPmatTicket(6),
        ];
        assert!(errs.iter().all(|e| !e.to_string().is_empty()));
    }
}
