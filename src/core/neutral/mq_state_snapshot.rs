//! Validated snapshot deserialization for [`super::MergeQueueState`].

use super::{
    norm_id, validate_entry_gate, MergeQueueState, MqEntry, MqEntryError, MAX_HOTFIX_DENIALS,
    MAX_RETIRED_SHAS_PER_PR, MAX_TRACKED_PRS,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Typed failure when deserializing a tampered or inconsistent merge-queue snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MqSnapshotError {
    InvalidNextSeq(u64),
    PrKeyMismatch {
        key: u64,
        entry_pr: u64,
    },
    InvalidEntry(MqEntryError),
    InvalidEnqueuedSeq {
        pr: u64,
        seq: u64,
        next_seq: u64,
    },
    DuplicateEnqueuedSeq {
        pr: u64,
        seq: u64,
    },
    EntryHeadStale {
        pr: u64,
        entry_head: String,
        expected: String,
    },
    HotfixDenialsExceeded {
        count: usize,
        max: usize,
    },
    RetiredShasExceeded {
        pr: u64,
        count: usize,
        max: usize,
    },
    TrackedPrsExceeded {
        count: usize,
        max: usize,
    },
}

impl fmt::Display for MqSnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidNextSeq(seq) => write!(f, "snapshot next_seq must be >= 1, got {seq}"),
            Self::PrKeyMismatch { key, entry_pr } => {
                write!(
                    f,
                    "snapshot entries key {key} != entry.pr_number {entry_pr}"
                )
            }
            Self::InvalidEntry(err) => write!(f, "snapshot entry failed gate: {err}"),
            Self::InvalidEnqueuedSeq { pr, seq, next_seq } => write!(
                f,
                "snapshot PR #{pr} enqueued_seq {seq} outside 1..{next_seq}"
            ),
            Self::DuplicateEnqueuedSeq { pr, seq } => {
                write!(f, "snapshot PR #{pr} reuses enqueued_seq {seq}")
            }
            Self::EntryHeadStale {
                pr,
                entry_head,
                expected,
            } => write!(
                f,
                "snapshot PR #{pr} queued head '{entry_head}' conflicts with '{expected}'"
            ),
            Self::HotfixDenialsExceeded { count, max } => {
                write!(f, "snapshot hotfix_denials {count} exceeds cap {max}")
            }
            Self::RetiredShasExceeded { pr, count, max } => {
                write!(
                    f,
                    "snapshot PR #{pr} retired_shas {count} exceeds cap {max}"
                )
            }
            Self::TrackedPrsExceeded { count, max } => {
                write!(f, "snapshot tracked PR count {count} exceeds cap {max}")
            }
        }
    }
}

impl std::error::Error for MqSnapshotError {}

#[derive(Deserialize)]
pub(super) struct RawMergeQueueState {
    repo: String,
    base_sha: String,
    hotfix_actors: Vec<String>,
    hotfix_denials: Vec<(u64, String)>,
    batch_epoch: u64,
    entries: BTreeMap<u64, MqEntry>,
    latest_head: BTreeMap<u64, String>,
    synced_head: BTreeMap<u64, String>,
    retired_shas: BTreeMap<u64, Vec<String>>,
    next_seq: u64,
}

impl TryFrom<RawMergeQueueState> for MergeQueueState {
    type Error = MqSnapshotError;

    fn try_from(raw: RawMergeQueueState) -> Result<Self, Self::Error> {
        if raw.next_seq == 0 {
            return Err(MqSnapshotError::InvalidNextSeq(raw.next_seq));
        }
        let hotfix_denials = normalize_denials(raw.hotfix_denials)?;
        let retired_shas = normalize_retired(raw.retired_shas)?;
        check_tracked_pr_cap(
            &raw.entries,
            &raw.latest_head,
            &raw.synced_head,
            &retired_shas,
        )?;
        let mut latest_head = raw.latest_head;
        validate_entries(
            &raw.entries,
            raw.next_seq,
            &mut latest_head,
            &raw.synced_head,
            &retired_shas,
        )?;
        validate_non_retired_heads(&latest_head, &raw.synced_head, &retired_shas)?;
        let hotfix_actors = raw
            .hotfix_actors
            .into_iter()
            .map(|s| norm_id(&s))
            .filter(|s| !s.is_empty())
            .collect();
        Ok(Self {
            repo: raw.repo,
            base_sha: raw.base_sha,
            hotfix_actors,
            hotfix_denials,
            batch_epoch: raw.batch_epoch,
            entries: raw.entries,
            latest_head,
            synced_head: raw.synced_head,
            retired_shas,
            next_seq: raw.next_seq,
        })
    }
}

fn normalize_denials(raw: Vec<(u64, String)>) -> Result<Vec<(u64, String)>, MqSnapshotError> {
    if raw.len() > MAX_HOTFIX_DENIALS {
        return Err(MqSnapshotError::HotfixDenialsExceeded {
            count: raw.len(),
            max: MAX_HOTFIX_DENIALS,
        });
    }
    let mut out = Vec::with_capacity(raw.len());
    for (pr, actor) in raw {
        let rec = (pr, norm_id(&actor));
        if !out.contains(&rec) {
            out.push(rec);
        }
    }
    Ok(out)
}

fn normalize_retired(
    raw: BTreeMap<u64, Vec<String>>,
) -> Result<BTreeMap<u64, Vec<String>>, MqSnapshotError> {
    let mut out = BTreeMap::new();
    for (pr, list) in raw {
        if list.len() > MAX_RETIRED_SHAS_PER_PR {
            return Err(MqSnapshotError::RetiredShasExceeded {
                pr,
                count: list.len(),
                max: MAX_RETIRED_SHAS_PER_PR,
            });
        }
        let mut dedup = Vec::with_capacity(list.len());
        for sha in list {
            if !sha.trim().is_empty() && !dedup.contains(&sha) {
                dedup.push(sha);
            }
        }
        if !dedup.is_empty() {
            out.insert(pr, dedup);
        }
    }
    Ok(out)
}

fn check_tracked_pr_cap(
    entries: &BTreeMap<u64, MqEntry>,
    latest_head: &BTreeMap<u64, String>,
    synced_head: &BTreeMap<u64, String>,
    retired_shas: &BTreeMap<u64, Vec<String>>,
) -> Result<(), MqSnapshotError> {
    let mut prs: BTreeSet<u64> = entries.keys().copied().collect();
    prs.extend(latest_head.keys().copied());
    prs.extend(synced_head.keys().copied());
    prs.extend(retired_shas.keys().copied());
    if prs.len() > MAX_TRACKED_PRS {
        return Err(MqSnapshotError::TrackedPrsExceeded {
            count: prs.len(),
            max: MAX_TRACKED_PRS,
        });
    }
    Ok(())
}

fn validate_entries(
    entries: &BTreeMap<u64, MqEntry>,
    next_seq: u64,
    latest_head: &mut BTreeMap<u64, String>,
    synced_head: &BTreeMap<u64, String>,
    retired_shas: &BTreeMap<u64, Vec<String>>,
) -> Result<(), MqSnapshotError> {
    let mut seen_seqs = BTreeSet::new();
    for (&key, entry) in entries {
        if key != entry.pr_number {
            return Err(MqSnapshotError::PrKeyMismatch {
                key,
                entry_pr: entry.pr_number,
            });
        }
        validate_entry_gate(entry).map_err(MqSnapshotError::InvalidEntry)?;
        validate_entry_seq(entry, next_seq, &mut seen_seqs)?;
        validate_entry_head(entry, latest_head, synced_head, retired_shas)?;
    }
    Ok(())
}

fn validate_entry_seq(
    entry: &MqEntry,
    next_seq: u64,
    seen_seqs: &mut BTreeSet<u64>,
) -> Result<(), MqSnapshotError> {
    if entry.enqueued_seq == 0 || entry.enqueued_seq >= next_seq {
        return Err(MqSnapshotError::InvalidEnqueuedSeq {
            pr: entry.pr_number,
            seq: entry.enqueued_seq,
            next_seq,
        });
    }
    if !seen_seqs.insert(entry.enqueued_seq) {
        return Err(MqSnapshotError::DuplicateEnqueuedSeq {
            pr: entry.pr_number,
            seq: entry.enqueued_seq,
        });
    }
    Ok(())
}

fn validate_entry_head(
    entry: &MqEntry,
    latest_head: &mut BTreeMap<u64, String>,
    synced_head: &BTreeMap<u64, String>,
    retired_shas: &BTreeMap<u64, Vec<String>>,
) -> Result<(), MqSnapshotError> {
    let pr = entry.pr_number;
    if retired_shas
        .get(&pr)
        .is_some_and(|list| list.iter().any(|s| s == &entry.head_sha))
    {
        return Err(MqSnapshotError::EntryHeadStale {
            pr,
            entry_head: entry.head_sha.clone(),
            expected: "non-retired head".into(),
        });
    }
    if let Some(latest) = latest_head.get(&pr) {
        if latest != &entry.head_sha {
            return Err(MqSnapshotError::EntryHeadStale {
                pr,
                entry_head: entry.head_sha.clone(),
                expected: latest.clone(),
            });
        }
    } else {
        latest_head.insert(pr, entry.head_sha.clone());
    }
    if let Some(synced) = synced_head.get(&pr) {
        if synced != &entry.head_sha {
            return Err(MqSnapshotError::EntryHeadStale {
                pr,
                entry_head: entry.head_sha.clone(),
                expected: synced.clone(),
            });
        }
    }
    Ok(())
}

fn validate_non_retired_heads(
    latest_head: &BTreeMap<u64, String>,
    synced_head: &BTreeMap<u64, String>,
    retired_shas: &BTreeMap<u64, Vec<String>>,
) -> Result<(), MqSnapshotError> {
    for (map, label) in [(latest_head, "latest_head"), (synced_head, "synced_head")] {
        for (&pr, sha) in map {
            if retired_shas
                .get(&pr)
                .is_some_and(|list| list.iter().any(|s| s == sha))
            {
                return Err(MqSnapshotError::EntryHeadStale {
                    pr,
                    entry_head: sha.clone(),
                    expected: format!("non-retired {label}"),
                });
            }
        }
    }
    Ok(())
}
