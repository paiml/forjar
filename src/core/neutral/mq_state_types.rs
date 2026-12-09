//! FJ-SERVERLESS-001 M03 (slice 1): merge-queue entry types, webhook events,
//! and the N23/C-25 quorum-receipt + `Pmat-Ticket:` entry gate.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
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
#[serde(deny_unknown_fields)]
pub struct QuorumReceipt {
    pub reviewed_sha: String,
    pub lane_models: Vec<String>,
    pub author_model: String,
    pub waived: bool,
}

/// Pull request entry candidate submitted to the merge queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MqEntry {
    pub pr_number: u64,
    pub head_sha: String,
    pub priority: MqPriority,
    pub enqueued_seq: u64,
    pub pmat_ticket: Option<String>,
    pub receipt: Option<QuorumReceipt>,
}

/// Typed rejection reasons for merge-queue entry (N23 / C-25 / C-18).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MqEntryError {
    MissingReceipt(u64),
    WaivedReceipt(u64),
    InsufficientLanes {
        pr: u64,
        lanes: usize,
    },
    EmptyAuthorModel(u64),
    AuthorModelInQuorum {
        pr: u64,
        model: String,
    },
    StaleReceiptSha {
        pr: u64,
        head: String,
        reviewed: String,
    },
    StaleHeadSha {
        pr: u64,
        submitted: String,
        latest: String,
    },
    MissingPmatTicket(u64),
    InvalidPmatTicket {
        pr: u64,
        ticket: String,
    },
    QueueFull {
        pr: u64,
        max: usize,
    },
    TooManyHotfixActors {
        count: usize,
        max: usize,
    },
    SequenceExhausted,
    EmptyHeadSha(u64),
    PrClosed(u64),
    PrNotClosed(u64),
    ReconcileRequired(u64),
}

impl fmt::Display for MqEntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingReceipt(pr) => write!(f, "PR #{pr} missing prah-quorum receipt (N23)"),
            Self::WaivedReceipt(pr) => write!(f, "PR #{pr} has waived quorum receipt (N23)"),
            Self::InsufficientLanes { pr, lanes } => write!(
                f,
                "PR #{pr} has {lanes} distinct quorum lanes (< 3 required)"
            ),
            Self::EmptyAuthorModel(pr) => {
                write!(f, "PR #{pr} quorum receipt missing author_model (N23)")
            }
            Self::AuthorModelInQuorum { pr, model } => {
                write!(f, "PR #{pr} quorum includes author model '{model}'")
            }
            Self::StaleReceiptSha { pr, head, reviewed } => {
                write!(f, "PR #{pr} receipt SHA {reviewed} != head {head}")
            }
            Self::StaleHeadSha {
                pr,
                submitted,
                latest,
            } => write!(f, "PR #{pr} submitted head {submitted} != latest {latest}"),
            Self::MissingPmatTicket(pr) => write!(f, "PR #{pr} missing Pmat-Ticket trailer (C-25)"),
            Self::InvalidPmatTicket { pr, ticket } => {
                write!(f, "PR #{pr} invalid Pmat-Ticket format '{ticket}' (C-25)")
            }
            Self::QueueFull { pr, max } => {
                write!(f, "PR #{pr} rejected: merge queue at capacity ({max})")
            }
            Self::TooManyHotfixActors { count, max } => {
                write!(f, "hotfix actor list has {count} entries (max {max})")
            }
            Self::SequenceExhausted => write!(f, "merge queue sequence counter exhausted"),
            Self::EmptyHeadSha(pr) => {
                write!(f, "PR #{pr} authoritative head SHA must be non-empty")
            }
            Self::PrClosed(pr) => {
                write!(
                    f,
                    "PR #{pr} is closed; explicit ReopenPr required if reopened"
                )
            }
            Self::PrNotClosed(pr) => {
                write!(f, "PR #{pr} is not closed; use ReconcileHead for open PRs")
            }
            Self::ReconcileRequired(pr) => {
                write!(
                    f,
                    "PR #{pr} head lineage diverged; authoritative ReconcileHead required"
                )
            }
        }
    }
}

impl std::error::Error for MqEntryError {}

/// Webhook or reconciler event folded into per-repository merge-queue state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MqEvent {
    Enqueue {
        entry: MqEntry,
        requested_hotfix_by: Option<String>,
    },
    Synchronize {
        pr_number: u64,
        before_sha: Option<String>,
        new_head_sha: String,
    },
    ReconcileHead {
        pr_number: u64,
        authoritative_head_sha: String,
    },
    ReopenPr {
        pr_number: u64,
        authoritative_head_sha: String,
    },
    Eject {
        pr_number: u64,
    },
    PrClosed {
        pr_number: u64,
    },
    BasePushed {
        new_base_sha: String,
    },
}

fn is_valid_ticket_id(ticket: &str) -> bool {
    let digits = ticket
        .strip_prefix("PMAT-")
        .or_else(|| ticket.strip_prefix('#'));
    digits.is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

/// Normalize actor and model identifiers (trimmed ASCII lowercase).
pub(crate) fn norm_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// Validate the merge-queue subset of release gate E (N23 / C-25):
/// valid `Pmat-Ticket` id (`PMAT-<n>` or `#<n>`), unwaived quorum receipt,
/// `>= 3` distinct non-empty lane models, non-empty `author_model` excluded
/// from all lanes (case- and whitespace-normalized), and `reviewed_sha == head_sha`
/// with a non-empty `head_sha`.
pub fn validate_entry_gate(entry: &MqEntry) -> Result<(), MqEntryError> {
    let raw_ticket = entry.pmat_ticket.as_deref().map(str::trim).unwrap_or("");
    if raw_ticket.is_empty() {
        return Err(MqEntryError::MissingPmatTicket(entry.pr_number));
    }
    if !is_valid_ticket_id(raw_ticket) {
        return Err(MqEntryError::InvalidPmatTicket {
            pr: entry.pr_number,
            ticket: raw_ticket.to_owned(),
        });
    }
    let Some(r) = &entry.receipt else {
        return Err(MqEntryError::MissingReceipt(entry.pr_number));
    };
    validate_receipt(entry.pr_number, &entry.head_sha, r)
}

fn validate_receipt(pr: u64, head_sha: &str, r: &QuorumReceipt) -> Result<(), MqEntryError> {
    if r.waived {
        return Err(MqEntryError::WaivedReceipt(pr));
    }
    let author = norm_id(&r.author_model);
    if author.is_empty() {
        return Err(MqEntryError::EmptyAuthorModel(pr));
    }
    let distinct: BTreeSet<String> = r
        .lane_models
        .iter()
        .map(|m| norm_id(m))
        .filter(|m| !m.is_empty())
        .collect();
    if distinct.len() < 3 {
        return Err(MqEntryError::InsufficientLanes {
            pr,
            lanes: distinct.len(),
        });
    }
    if distinct.contains(&author) {
        return Err(MqEntryError::AuthorModelInQuorum {
            pr,
            model: r.author_model.trim().to_owned(),
        });
    }
    if head_sha.trim().is_empty() || r.reviewed_sha != head_sha {
        return Err(MqEntryError::StaleReceiptSha {
            pr,
            head: head_sha.to_owned(),
            reviewed: r.reviewed_sha.clone(),
        });
    }
    Ok(())
}

#[cfg(test)]
#[path = "mq_state_types_tests.rs"]
mod tests;
