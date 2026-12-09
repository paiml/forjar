//! FJ-SERVERLESS-001 M03 (slice 3): strict fail-closed snapshot deserialization for
//! [`super::MergeQueueState`]. Rejects unknown fields (`deny_unknown_fields`), duplicate JSON map
//! keys (`entries`/`current_head`/`seen_heads`), duplicate set/list elements (`reconcile_required`,
//! `hotfix_actors`, `hotfix_denials`, `closed_prs`, per-PR `seen_heads`), non-canonical actors,
//! empty `seen_heads` lists, capacity overflows, and cross-field/entry-gate violations.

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
    InvalidActor {
        field: &'static str,
        actor: String,
    },
    DuplicateEntry {
        field: &'static str,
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
            Self::InvalidActor { field, actor } => {
                write!(f, "snapshot {field} contains invalid actor '{actor}'")
            }
            Self::DuplicateEntry { field, detail } => {
                write!(f, "snapshot {field} contains duplicate entry: {detail}")
            }
        }
    }
}

impl std::error::Error for MqSnapshotError {}

fn de_unique_map<'de, D: Deserializer<'de>, K, V>(d: D) -> Result<BTreeMap<K, V>, D::Error>
where
    K: Ord + Deserialize<'de> + fmt::Display,
    V: Deserialize<'de>,
{
    struct Vis<K, V>(PhantomData<(K, V)>);
    impl<'de, K: Ord + Deserialize<'de> + fmt::Display, V: Deserialize<'de>> Visitor<'de>
        for Vis<K, V>
    {
        type Value = BTreeMap<K, V>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a map with unique keys")
        }
        fn visit_map<M: MapAccess<'de>>(self, mut m: M) -> Result<Self::Value, M::Error> {
            let mut out = BTreeMap::new();
            while let Some((k, v)) = m.next_entry::<K, V>()? {
                if out.contains_key(&k) {
                    return Err(de::Error::custom(format!("duplicate map key {k}")));
                }
                out.insert(k, v);
            }
            Ok(out)
        }
    }
    d.deserialize_map(Vis(PhantomData))
}

fn de_unique_set<'de, D: Deserializer<'de>, T: Ord + Deserialize<'de> + fmt::Display>(
    d: D,
) -> Result<BTreeSet<T>, D::Error> {
    struct Vis<T>(PhantomData<T>);
    impl<'de, T: Ord + Deserialize<'de> + fmt::Display> Visitor<'de> for Vis<T> {
        type Value = BTreeSet<T>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a sequence with unique elements")
        }
        fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
            let mut out = BTreeSet::new();
            while let Some(elem) = seq.next_element::<T>()? {
                if out.contains(&elem) {
                    return Err(de::Error::custom(format!("duplicate set element {elem}")));
                }
                out.insert(elem);
            }
            Ok(out)
        }
    }
    d.deserialize_seq(Vis(PhantomData))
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

fn is_canonical_actor(actor: &str) -> bool {
    !actor.is_empty() && norm_id(actor) == actor
}

fn validate_actors(raw: Vec<String>) -> Result<BTreeSet<String>, MqSnapshotError> {
    if raw.len() > MAX_HOTFIX_ACTORS {
        return Err(MqSnapshotError::HotfixActorsExceeded {
            count: raw.len(),
            max: MAX_HOTFIX_ACTORS,
        });
    }
    let mut out = BTreeSet::new();
    for actor in raw {
        if !is_canonical_actor(&actor) {
            return Err(MqSnapshotError::InvalidActor {
                field: "hotfix_actors",
                actor,
            });
        }
        if !out.insert(actor.clone()) {
            return Err(MqSnapshotError::DuplicateEntry {
                field: "hotfix_actors",
                detail: actor,
            });
        }
    }
    Ok(out)
}

fn validate_denials(raw: Vec<(u64, String)>) -> Result<Vec<(u64, String)>, MqSnapshotError> {
    if raw.len() > MAX_HOTFIX_DENIALS {
        return Err(MqSnapshotError::HotfixDenialsExceeded {
            count: raw.len(),
            max: MAX_HOTFIX_DENIALS,
        });
    }
    let mut seen = BTreeSet::new();
    for (pr, actor) in &raw {
        if actor != "<blank>" && !is_canonical_actor(actor) {
            return Err(MqSnapshotError::InvalidActor {
                field: "hotfix_denials",
                actor: actor.clone(),
            });
        }
        if !seen.insert((*pr, actor.clone())) {
            return Err(MqSnapshotError::DuplicateEntry {
                field: "hotfix_denials",
                detail: format!("PR #{pr} actor '{actor}'"),
            });
        }
    }
    Ok(raw)
}

fn validate_closed(raw: Vec<u64>) -> Result<Vec<u64>, MqSnapshotError> {
    if raw.len() > MAX_CLOSED_TOMBSTONES {
        return Err(MqSnapshotError::ClosedTombstonesExceeded {
            count: raw.len(),
            max: MAX_CLOSED_TOMBSTONES,
        });
    }
    let mut seen = BTreeSet::new();
    for &pr in &raw {
        if !seen.insert(pr) {
            return Err(MqSnapshotError::DuplicateEntry {
                field: "closed_prs",
                detail: format!("PR #{pr}"),
            });
        }
    }
    Ok(raw)
}

fn validate_pr_seen_heads(pr: u64, list: &[String]) -> Result<(), MqSnapshotError> {
    if list.is_empty() {
        return Err(MqSnapshotError::InvalidHeadSha {
            pr,
            detail: "empty seen_heads list".into(),
        });
    }
    if list.len() > MAX_SEEN_HEADS_PER_PR {
        return Err(MqSnapshotError::SeenHeadsExceeded {
            pr,
            count: list.len(),
            max: MAX_SEEN_HEADS_PER_PR,
        });
    }
    let mut seen = BTreeSet::new();
    for sha in list {
        if sha.trim().is_empty() {
            return Err(MqSnapshotError::InvalidHeadSha {
                pr,
                detail: "blank SHA in seen_heads".into(),
            });
        }
        if !seen.insert(sha.as_str()) {
            return Err(MqSnapshotError::DuplicateEntry {
                field: "seen_heads",
                detail: format!("PR #{pr} SHA '{sha}'"),
            });
        }
    }
    Ok(())
}

fn validate_seen_heads(
    raw: BTreeMap<u64, Vec<String>>,
) -> Result<BTreeMap<u64, Vec<String>>, MqSnapshotError> {
    for (&pr, list) in &raw {
        validate_pr_seen_heads(pr, list)?;
    }
    Ok(raw)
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
