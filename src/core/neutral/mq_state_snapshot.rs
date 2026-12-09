//! FJ-SERVERLESS-001 M03 (slice 3): validated snapshot deserialization for
//! [`super::MergeQueueState`], rejecting malformed or cross-field-inconsistent snapshots.
//!
//! Validation vs. normalization:
//! - Unknown top-level fields fail closed via `#[serde(deny_unknown_fields)]`; duplicate map
//!   keys in `entries`/`current_head`/`seen_heads` and duplicate elements in `reconcile_required`
//!   fail closed via custom serde deserializers (`de_unique_map` / `de_unique_set`).
//! - Scalar, raw-input capacity (checked before deduplication so oversized raw lists cannot
//!   bypass caps), disjointness, head-lineage, and entry-gate checks fail closed with
//!   [`MqSnapshotError`].
//! - Normalization matches live `MergeQueueState` constructors/handlers: `hotfix_actors` are
//!   trimmed/lowercased/blank-dropped/deduped; `hotfix_denials` normalize blank actors to
//!   `"<blank>"` and dedup in first-occurrence FIFO order; `closed_prs` dedups in first-occurrence
//!   FIFO order; per-PR `seen_heads` dedups in last-occurrence LRU recency order (matching
//!   `MergeQueueState::record_seen_head`).

use super::{
    norm_id, validate_entry_gate, MergeQueueState, MqEntry, MqEntryError, MAX_CLOSED_TOMBSTONES,
    MAX_HOTFIX_ACTORS, MAX_HOTFIX_DENIALS, MAX_SEEN_HEADS_PER_PR, MAX_TRACKED_PRS,
};
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::marker::PhantomData;

/// Typed failure when deserializing a malformed or inconsistent merge-queue snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MqSnapshotError {
    BlankRepo,
    BlankBaseSha,
    InvalidNextSeq(u64),
    InvalidBatchEpoch(u64),
    HotfixActorsExceeded {
        count: usize,
        max: usize,
    },
    HotfixDenialsExceeded {
        count: usize,
        max: usize,
    },
    ClosedTombstonesExceeded {
        count: usize,
        max: usize,
    },
    SeenHeadsExceeded {
        pr: u64,
        count: usize,
        max: usize,
    },
    TrackedPrsExceeded {
        count: usize,
        max: usize,
    },
    ClosedPrStillActive(u64),
    ReconcileRequiredPrQueued(u64),
    OrphanSeenHeads(u64),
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
    EntryHeadMismatch {
        pr: u64,
        entry_head: String,
        current_head: Option<String>,
    },
    InvalidHeadSha {
        pr: u64,
        detail: String,
    },
}

impl fmt::Display for MqSnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlankRepo => f.write_str("snapshot repo must be non-empty"),
            Self::BlankBaseSha => f.write_str("snapshot base_sha must be non-empty"),
            Self::InvalidNextSeq(seq) => {
                write!(f, "snapshot next_seq must be in 1..u64::MAX, got {seq}")
            }
            Self::InvalidBatchEpoch(ep) => {
                write!(f, "snapshot batch_epoch must be < u64::MAX, got {ep}")
            }
            Self::HotfixActorsExceeded { count, max } => {
                write!(f, "snapshot hotfix_actors {count} exceeds cap {max}")
            }
            Self::HotfixDenialsExceeded { count, max } => {
                write!(f, "snapshot hotfix_denials {count} exceeds cap {max}")
            }
            Self::ClosedTombstonesExceeded { count, max } => {
                write!(f, "snapshot closed_prs {count} exceeds cap {max}")
            }
            Self::SeenHeadsExceeded { pr, count, max } => {
                write!(f, "snapshot PR #{pr} seen_heads {count} exceeds cap {max}")
            }
            Self::TrackedPrsExceeded { count, max } => {
                write!(f, "snapshot tracked PR count {count} exceeds cap {max}")
            }
            Self::ClosedPrStillActive(pr) => {
                write!(f, "snapshot closed PR #{pr} also appears in active state")
            }
            Self::ReconcileRequiredPrQueued(pr) => {
                write!(
                    f,
                    "snapshot PR #{pr} is in reconcile_required and still queued"
                )
            }
            Self::OrphanSeenHeads(pr) => {
                write!(
                    f,
                    "snapshot PR #{pr} has seen_heads without active or closed tracking"
                )
            }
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
            Self::EntryHeadMismatch {
                pr,
                entry_head,
                current_head,
            } => write!(
                f,
                "snapshot PR #{pr} entry head '{entry_head}' != current_head {current_head:?}"
            ),
            Self::InvalidHeadSha { pr, detail } => {
                write!(f, "snapshot PR #{pr} invalid head SHA: {detail}")
            }
        }
    }
}

impl std::error::Error for MqSnapshotError {}

fn de_unique_map<'de, D, K, V>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
where
    D: Deserializer<'de>,
    K: Ord + Deserialize<'de> + fmt::Display,
    V: Deserialize<'de>,
{
    struct UniqueMapVisitor<K, V>(PhantomData<(K, V)>);
    impl<'de, K, V> Visitor<'de> for UniqueMapVisitor<K, V>
    where
        K: Ord + Deserialize<'de> + fmt::Display,
        V: Deserialize<'de>,
    {
        type Value = BTreeMap<K, V>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a map with unique keys")
        }
        fn visit_map<M: MapAccess<'de>>(self, mut access: M) -> Result<Self::Value, M::Error> {
            let mut map = BTreeMap::new();
            while let Some((k, v)) = access.next_entry::<K, V>()? {
                if map.contains_key(&k) {
                    return Err(de::Error::custom(format!("duplicate map key {k}")));
                }
                map.insert(k, v);
            }
            Ok(map)
        }
    }
    deserializer.deserialize_map(UniqueMapVisitor(PhantomData))
}

fn de_unique_set<'de, D, T>(deserializer: D) -> Result<BTreeSet<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Ord + Deserialize<'de> + fmt::Display,
{
    struct UniqueSetVisitor<T>(PhantomData<T>);
    impl<'de, T> Visitor<'de> for UniqueSetVisitor<T>
    where
        T: Ord + Deserialize<'de> + fmt::Display,
    {
        type Value = BTreeSet<T>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a sequence with unique elements")
        }
        fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
            let mut set = BTreeSet::new();
            while let Some(elem) = seq.next_element::<T>()? {
                if set.contains(&elem) {
                    return Err(de::Error::custom(format!("duplicate set element {elem}")));
                }
                set.insert(elem);
            }
            Ok(set)
        }
    }
    deserializer.deserialize_seq(UniqueSetVisitor(PhantomData))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawMergeQueueState {
    pub(super) repo: String,
    pub(super) base_sha: String,
    pub(super) hotfix_actors: Vec<String>,
    pub(super) hotfix_denials: Vec<(u64, String)>,
    pub(super) batch_epoch: u64,
    #[serde(deserialize_with = "de_unique_map")]
    pub(super) entries: BTreeMap<u64, MqEntry>,
    #[serde(deserialize_with = "de_unique_map")]
    pub(super) current_head: BTreeMap<u64, String>,
    #[serde(deserialize_with = "de_unique_map")]
    pub(super) seen_heads: BTreeMap<u64, Vec<String>>,
    #[serde(deserialize_with = "de_unique_set")]
    pub(super) reconcile_required: BTreeSet<u64>,
    pub(super) closed_prs: Vec<u64>,
    pub(super) next_seq: u64,
}

impl TryFrom<RawMergeQueueState> for MergeQueueState {
    type Error = MqSnapshotError;

    fn try_from(raw: RawMergeQueueState) -> Result<Self, Self::Error> {
        if raw.repo.trim().is_empty() {
            return Err(MqSnapshotError::BlankRepo);
        }
        if raw.base_sha.trim().is_empty() {
            return Err(MqSnapshotError::BlankBaseSha);
        }
        if raw.next_seq == 0 || raw.next_seq == u64::MAX {
            return Err(MqSnapshotError::InvalidNextSeq(raw.next_seq));
        }
        if raw.batch_epoch == u64::MAX {
            return Err(MqSnapshotError::InvalidBatchEpoch(raw.batch_epoch));
        }
        let hotfix_actors = validate_actors(raw.hotfix_actors)?;
        let hotfix_denials = validate_denials(raw.hotfix_denials)?;
        let closed_prs = validate_closed(raw.closed_prs)?;
        let seen_heads = validate_seen_heads(raw.seen_heads)?;
        let active_prs =
            collect_active_prs(&raw.entries, &raw.current_head, &raw.reconcile_required)?;
        validate_disjoint_sets(
            &active_prs,
            &raw.entries,
            &raw.reconcile_required,
            &closed_prs,
            &seen_heads,
        )?;
        validate_current_heads(&raw.current_head, &seen_heads)?;
        validate_entries(&raw.entries, raw.next_seq, &raw.current_head)?;
        Ok(Self {
            repo: raw.repo,
            base_sha: raw.base_sha,
            hotfix_actors,
            hotfix_denials,
            batch_epoch: raw.batch_epoch,
            entries: raw.entries,
            current_head: raw.current_head,
            seen_heads,
            reconcile_required: raw.reconcile_required,
            closed_prs,
            next_seq: raw.next_seq,
        })
    }
}

fn validate_actors(raw: Vec<String>) -> Result<BTreeSet<String>, MqSnapshotError> {
    if raw.len() > MAX_HOTFIX_ACTORS {
        return Err(MqSnapshotError::HotfixActorsExceeded {
            count: raw.len(),
            max: MAX_HOTFIX_ACTORS,
        });
    }
    Ok(raw
        .into_iter()
        .map(|s| norm_id(&s))
        .filter(|s| !s.is_empty())
        .collect())
}

fn validate_denials(raw: Vec<(u64, String)>) -> Result<Vec<(u64, String)>, MqSnapshotError> {
    if raw.len() > MAX_HOTFIX_DENIALS {
        return Err(MqSnapshotError::HotfixDenialsExceeded {
            count: raw.len(),
            max: MAX_HOTFIX_DENIALS,
        });
    }
    let mut out = Vec::with_capacity(raw.len());
    for (pr, actor) in raw {
        let norm = norm_id(&actor);
        let key = if norm.is_empty() {
            "<blank>".to_owned()
        } else {
            norm
        };
        let rec = (pr, key);
        if !out.contains(&rec) {
            out.push(rec);
        }
    }
    Ok(out)
}

fn validate_closed(raw: Vec<u64>) -> Result<Vec<u64>, MqSnapshotError> {
    if raw.len() > MAX_CLOSED_TOMBSTONES {
        return Err(MqSnapshotError::ClosedTombstonesExceeded {
            count: raw.len(),
            max: MAX_CLOSED_TOMBSTONES,
        });
    }
    let mut out = Vec::with_capacity(raw.len());
    for pr in raw {
        if !out.contains(&pr) {
            out.push(pr);
        }
    }
    Ok(out)
}

fn validate_seen_heads(
    raw: BTreeMap<u64, Vec<String>>,
) -> Result<BTreeMap<u64, Vec<String>>, MqSnapshotError> {
    let mut out = BTreeMap::new();
    for (pr, list) in raw {
        if list.len() > MAX_SEEN_HEADS_PER_PR {
            return Err(MqSnapshotError::SeenHeadsExceeded {
                pr,
                count: list.len(),
                max: MAX_SEEN_HEADS_PER_PR,
            });
        }
        let mut dedup = Vec::with_capacity(list.len());
        for sha in list {
            if sha.trim().is_empty() {
                return Err(MqSnapshotError::InvalidHeadSha {
                    pr,
                    detail: "blank SHA in seen_heads".into(),
                });
            }
            if let Some(pos) = dedup.iter().position(|s| s == &sha) {
                dedup.remove(pos);
            }
            dedup.push(sha);
        }
        if !dedup.is_empty() {
            out.insert(pr, dedup);
        }
    }
    Ok(out)
}

fn collect_active_prs(
    entries: &BTreeMap<u64, MqEntry>,
    current_head: &BTreeMap<u64, String>,
    reconcile_required: &BTreeSet<u64>,
) -> Result<BTreeSet<u64>, MqSnapshotError> {
    let mut active: BTreeSet<u64> = entries.keys().copied().collect();
    active.extend(current_head.keys().copied());
    active.extend(reconcile_required.iter().copied());
    if active.len() > MAX_TRACKED_PRS {
        return Err(MqSnapshotError::TrackedPrsExceeded {
            count: active.len(),
            max: MAX_TRACKED_PRS,
        });
    }
    Ok(active)
}

fn validate_disjoint_sets(
    active_prs: &BTreeSet<u64>,
    entries: &BTreeMap<u64, MqEntry>,
    reconcile_required: &BTreeSet<u64>,
    closed_prs: &[u64],
    seen_heads: &BTreeMap<u64, Vec<String>>,
) -> Result<(), MqSnapshotError> {
    let closed_set: BTreeSet<u64> = closed_prs.iter().copied().collect();
    for &pr in &closed_set {
        if active_prs.contains(&pr) {
            return Err(MqSnapshotError::ClosedPrStillActive(pr));
        }
    }
    for &pr in reconcile_required {
        if entries.contains_key(&pr) {
            return Err(MqSnapshotError::ReconcileRequiredPrQueued(pr));
        }
    }
    for &pr in seen_heads.keys() {
        if !active_prs.contains(&pr) && !closed_set.contains(&pr) {
            return Err(MqSnapshotError::OrphanSeenHeads(pr));
        }
    }
    Ok(())
}

fn validate_current_heads(
    current_head: &BTreeMap<u64, String>,
    seen_heads: &BTreeMap<u64, Vec<String>>,
) -> Result<(), MqSnapshotError> {
    for (&pr, cur) in current_head {
        if cur.trim().is_empty() {
            return Err(MqSnapshotError::InvalidHeadSha {
                pr,
                detail: "blank SHA in current_head".into(),
            });
        }
        let recorded = seen_heads
            .get(&pr)
            .is_some_and(|list| list.iter().any(|s| s == cur));
        if !recorded {
            return Err(MqSnapshotError::InvalidHeadSha {
                pr,
                detail: format!("current_head '{cur}' missing from seen_heads"),
            });
        }
    }
    Ok(())
}

fn validate_entries(
    entries: &BTreeMap<u64, MqEntry>,
    next_seq: u64,
    current_head: &BTreeMap<u64, String>,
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
        if current_head.get(&entry.pr_number) != Some(&entry.head_sha) {
            return Err(MqSnapshotError::EntryHeadMismatch {
                pr: entry.pr_number,
                entry_head: entry.head_sha.clone(),
                current_head: current_head.get(&entry.pr_number).cloned(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "mq_state_snapshot_tests.rs"]
mod tests;
