//! FJ-SERVERLESS-001 M03: merge-queue state fold, priority/FIFO ordering (C-15/C-17),
//! C-18 freshness/lineage, N22 hotfix auth, N23/C-25 entry gates, and snapshot deserialization.

use crate::core::neutral::mq_state_types::{
    norm_id, validate_entry_gate, MqEntry, MqEntryError, MqEvent, MqPriority,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[path = "mq_state_snapshot.rs"]
mod mq_state_snapshot;
pub use mq_state_snapshot::MqSnapshotError;

/// Maximum authorized hotfix actors retained in queue state.
pub const MAX_HOTFIX_ACTORS: usize = 64;

/// Maximum retained unauthorized-hotfix audit records (FIFO eviction).
pub const MAX_HOTFIX_DENIALS: usize = 256;

/// Maximum active or tracked pull requests retained in queue state.
pub const MAX_TRACKED_PRS: usize = 1024;

/// Bounded FIFO closed-PR tombstone window rejecting late/replayed events after `PrClosed`.
pub const MAX_CLOSED_TOMBSTONES: usize = 1024;

/// Maximum distinct historical head SHAs retained per tracked PR for cycle/replay detection.
pub const MAX_SEEN_HEADS_PER_PR: usize = 64;

/// Event-sourced per-repository merge queue state (§8.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "mq_state_snapshot::RawMergeQueueState")]
pub struct MergeQueueState {
    repo: String,
    base_sha: String,
    hotfix_actors: BTreeSet<String>,
    hotfix_denials: Vec<(u64, String)>,
    batch_epoch: u64,
    entries: BTreeMap<u64, MqEntry>,
    current_head: BTreeMap<u64, String>,
    seen_heads: BTreeMap<u64, Vec<String>>,
    reconcile_required: BTreeSet<u64>,
    closed_prs: Vec<u64>,
    next_seq: u64,
}

impl MergeQueueState {
    /// Create an empty queue state. Normalizes and deduplicates non-empty `hotfix_actors`;
    /// fails closed with [`MqEntryError::TooManyHotfixActors`] if more than [`MAX_HOTFIX_ACTORS`]
    /// distinct actors are configured (never silently drops operator-configured actors).
    pub fn new(
        repo: impl Into<String>,
        base_sha: impl Into<String>,
        hotfix_actors: &[&str],
    ) -> Result<Self, MqEntryError> {
        let deduped: BTreeSet<String> = hotfix_actors
            .iter()
            .map(|s| norm_id(s))
            .filter(|s| !s.is_empty())
            .collect();
        if deduped.len() > MAX_HOTFIX_ACTORS {
            return Err(MqEntryError::TooManyHotfixActors {
                count: deduped.len(),
                max: MAX_HOTFIX_ACTORS,
            });
        }
        Ok(Self {
            repo: repo.into(),
            base_sha: base_sha.into(),
            hotfix_actors: deduped,
            hotfix_denials: Vec::new(),
            batch_epoch: 0,
            entries: BTreeMap::new(),
            current_head: BTreeMap::new(),
            seen_heads: BTreeMap::new(),
            reconcile_required: BTreeSet::new(),
            closed_prs: Vec::new(),
            next_seq: 1,
        })
    }

    /// Repository identifier (`owner/repo`).
    pub fn repo(&self) -> &str {
        &self.repo
    }

    /// Current base branch commit SHA (mutated exclusively via [`MqEvent::BasePushed`]).
    pub fn base_sha(&self) -> &str {
        &self.base_sha
    }

    /// Generation counter incremented (wrapping on `u64::MAX`) on queue-invalidating state
    /// changes (`Hotfix` preemption, priority change, head changes that invalidate a queued
    /// entry, eject of a queued entry, `PrClosed` of a queued entry, `BasePushed`).
    /// Tail `Normal` appends and head updates on unqueued PRs do not bump epoch.
    pub fn batch_epoch(&self) -> u64 {
        self.batch_epoch
    }

    /// Deduplicated bounded FIFO audit log of unique unauthorized hotfix requests
    /// `(pr_number, actor_or_blank_sentinel)` (capped at [`MAX_HOTFIX_DENIALS`]); repeated
    /// denials for the same `(pr, actor)` pair are collapsed. Non-blank actors are normalized
    /// (trimmed ASCII lowercase) and blank actors are recorded under `"<blank>"`.
    pub fn hotfix_denials(&self) -> &[(u64, String)] {
        &self.hotfix_denials
    }

    /// Authorized hotfix actors (normalized, deduplicated, capped at [`MAX_HOTFIX_ACTORS`]).
    pub fn hotfix_actors(&self) -> &BTreeSet<String> {
        &self.hotfix_actors
    }

    /// Pull requests whose webhook head lineage diverged and that require an authoritative
    /// [`MqEvent::ReconcileHead`] (or [`MqEvent::PrClosed`]) before further enqueue/sync events.
    pub fn reconcile_required(&self) -> &BTreeSet<u64> {
        &self.reconcile_required
    }

    /// Fold one webhook or reconciler event into queue state.
    ///
    /// Upstream caller responsibilities (FJ-SERVERLESS-001 §2.1):
    /// - Any non-monotonic `Synchronize` (blank `new_head_sha` -> [`MqEntryError::EmptyHeadSha`],
    ///   which also marks any tracked open PR `reconcile_required` and ejects its queued entry;
    ///   mismatched `before_sha` including exact redeliveries `A->B` when `current_head == B`;
    ///   unknown/absent `before_sha` on a tracked PR when `new_head_sha != current_head` — a
    ///   same-head `Synchronize` with absent or matching `before_sha` is an idempotent no-op; or
    ///   any cycle/revert revisiting a SHA in the PR's bounded [`MAX_SEEN_HEADS_PER_PR`] (64) LRU
    ///   history) fails closed with [`MqEntryError::ReconcileRequired`]. Exact redeliveries eject
    ///   the PR and require `ReconcileHead` so a reordered revert `A->B` is never confused with a
    ///   duplicate; callers wanting idempotent redelivery must deduplicate deliveries before
    ///   calling `apply_event`. Divergent and blocked-state `Synchronize` events also record their
    ///   SHAs in `seen_heads` (bounded to the 64 most recently recorded SHAs per PR; replay
    ///   protection covers those 64 SHAs, and if a rejected SHA later becomes the real head one
    ///   `ReconcileHead` confirms it).
    /// - [`MqEvent::ReconcileHead`] pins an open PR from a fresh GitHub API read-back, clearing
    ///   `reconcile_required`; fails closed with [`MqEntryError::EmptyHeadSha`] on blank SHAs
    ///   and [`MqEntryError::PrClosed`] on tombstoned PRs.
    /// - [`MqEvent::ReopenPr`] requires the PR to be tombstoned (else [`MqEntryError::PrNotClosed`]),
    ///   requires a non-empty SHA (else [`MqEntryError::EmptyHeadSha`]), checks capacity before
    ///   clearing the tombstone, and preserves pre-close `seen_heads` so stale pre-close sync
    ///   replays after reopen still fail closed.
    /// - Callers emit [`MqEvent::PrClosed`] on close/merge to reclaim [`MAX_TRACKED_PRS`] slots.
    ///   `closed_prs` retains [`MAX_CLOSED_TOMBSTONES`] (1024) FIFO tombstones (evicting the
    ///   oldest PR's tombstone and `seen_heads` together); `seen_heads` retains
    ///   [`MAX_SEEN_HEADS_PER_PR`] (64) SHAs per PR in LRU recency order (never evicting
    ///   `current_head`). Beyond the 1024-closure window, open-state verification is the caller's
    ///   responsibility.
    /// - N22 hotfix authorization runs only after freshness, `validate_entry_gate`, capacity, and
    ///   sequence checks all succeed. `Enqueue` ignores caller-supplied `entry.priority` and
    ///   derives priority exclusively from `requested_hotfix_by` against `hotfix_actors`
    ///   (preserving existing `Hotfix` priority on same-head re-enqueue).
    pub fn apply_event(&mut self, event: MqEvent) -> Result<(), MqEntryError> {
        match event {
            MqEvent::Enqueue {
                entry,
                requested_hotfix_by,
            } => self.apply_enqueue(entry, requested_hotfix_by),
            MqEvent::Synchronize {
                pr_number,
                before_sha,
                new_head_sha,
            } => self.apply_synchronize(pr_number, before_sha.as_deref(), new_head_sha),
            MqEvent::ReconcileHead {
                pr_number,
                authoritative_head_sha,
            } => self.apply_reconcile_head(pr_number, authoritative_head_sha),
            MqEvent::ReopenPr {
                pr_number,
                authoritative_head_sha,
            } => self.apply_reopen_pr(pr_number, authoritative_head_sha),
            MqEvent::Eject { pr_number } => {
                self.apply_eject(pr_number);
                Ok(())
            }
            MqEvent::PrClosed { pr_number } => {
                self.prune_pr(pr_number);
                Ok(())
            }
            MqEvent::BasePushed { new_base_sha } => {
                self.apply_base_pushed(new_base_sha);
                Ok(())
            }
        }
    }

    fn prune_pr(&mut self, pr_number: u64) {
        if self.entries.remove(&pr_number).is_some() {
            self.bump_epoch();
        }
        self.current_head.remove(&pr_number);
        self.reconcile_required.remove(&pr_number);
        self.record_closed(pr_number);
    }

    fn record_closed(&mut self, pr_number: u64) {
        if self.closed_prs.contains(&pr_number) {
            return;
        }
        if self.closed_prs.len() >= MAX_CLOSED_TOMBSTONES {
            let evicted = self.closed_prs.remove(0);
            self.seen_heads.remove(&evicted);
        }
        self.closed_prs.push(pr_number);
    }

    fn is_closed(&self, pr_number: u64) -> bool {
        self.closed_prs.contains(&pr_number)
    }

    fn bump_epoch(&mut self) {
        self.batch_epoch = self.batch_epoch.wrapping_add(1);
    }

    fn apply_enqueue(
        &mut self,
        mut entry: MqEntry,
        requested_hotfix_by: Option<String>,
    ) -> Result<(), MqEntryError> {
        let pr = entry.pr_number;
        self.check_enqueue_freshness(pr, &entry.head_sha)?;
        validate_entry_gate(&entry)?;
        self.check_pr_capacity(pr)?;
        let prev = self.entries.get(&pr).cloned();
        let next_seq_after = if prev.is_some() {
            None
        } else {
            Some(
                self.next_seq
                    .checked_add(1)
                    .ok_or(MqEntryError::SequenceExhausted)?,
            )
        };
        let existing_priority = prev.as_ref().map(|p| p.priority);
        entry.priority = self.resolve_priority(pr, requested_hotfix_by, existing_priority);
        self.insert_entry(entry, prev, next_seq_after);
        Ok(())
    }

    fn check_enqueue_freshness(&self, pr: u64, head_sha: &str) -> Result<(), MqEntryError> {
        if self.is_closed(pr) {
            return Err(MqEntryError::PrClosed(pr));
        }
        if self.reconcile_required.contains(&pr) {
            return Err(MqEntryError::ReconcileRequired(pr));
        }
        if let Some(cur) = self.current_head.get(&pr) {
            if cur.as_str() != head_sha {
                return Err(MqEntryError::StaleHeadSha {
                    pr,
                    submitted: head_sha.to_owned(),
                    latest: cur.clone(),
                });
            }
        }
        Ok(())
    }

    fn insert_entry(&mut self, mut entry: MqEntry, prev: Option<MqEntry>, next_seq: Option<u64>) {
        let pr = entry.pr_number;
        match prev {
            Some(prev) => {
                entry.enqueued_seq = prev.enqueued_seq;
                if prev.priority != entry.priority {
                    self.bump_epoch();
                }
            }
            None => {
                entry.enqueued_seq = self.next_seq;
                if let Some(next) = next_seq {
                    self.next_seq = next;
                }
                if entry.priority == MqPriority::Hotfix {
                    self.bump_epoch();
                }
            }
        }
        self.record_seen_head(pr, &entry.head_sha);
        self.current_head.insert(pr, entry.head_sha.clone());
        self.entries.insert(pr, entry);
    }

    fn resolve_priority(
        &mut self,
        pr: u64,
        requested_hotfix_by: Option<String>,
        existing_priority: Option<MqPriority>,
    ) -> MqPriority {
        match requested_hotfix_by {
            Some(actor) if self.hotfix_actors.contains(&norm_id(&actor)) => MqPriority::Hotfix,
            Some(actor) => {
                self.record_hotfix_denial(pr, &actor);
                existing_priority.unwrap_or(MqPriority::Normal)
            }
            None => existing_priority.unwrap_or(MqPriority::Normal),
        }
    }

    fn record_hotfix_denial(&mut self, pr: u64, actor: &str) {
        let norm = norm_id(actor);
        let key = if norm.is_empty() {
            "<blank>".to_owned()
        } else {
            norm
        };
        let record = (pr, key);
        if self.hotfix_denials.contains(&record) {
            return;
        }
        if self.hotfix_denials.len() >= MAX_HOTFIX_DENIALS {
            self.hotfix_denials.remove(0);
        }
        self.hotfix_denials.push(record);
    }

    fn tracked_pr_count(&self) -> usize {
        let mut prs: BTreeSet<u64> = self.entries.keys().copied().collect();
        prs.extend(self.current_head.keys().copied());
        prs.extend(self.reconcile_required.iter().copied());
        prs.len()
    }

    fn is_tracked(&self, pr: u64) -> bool {
        self.entries.contains_key(&pr)
            || self.current_head.contains_key(&pr)
            || self.reconcile_required.contains(&pr)
    }

    fn check_pr_capacity(&self, pr: u64) -> Result<(), MqEntryError> {
        let upper_bound =
            self.entries.len() + self.current_head.len() + self.reconcile_required.len();
        if self.is_tracked(pr)
            || upper_bound < MAX_TRACKED_PRS
            || self.tracked_pr_count() < MAX_TRACKED_PRS
        {
            return Ok(());
        }
        Err(MqEntryError::QueueFull {
            pr,
            max: MAX_TRACKED_PRS,
        })
    }

    fn mark_reconcile_required(&mut self, pr_number: u64) -> Result<(), MqEntryError> {
        if self.entries.remove(&pr_number).is_some() {
            self.bump_epoch();
        }
        self.reconcile_required.insert(pr_number);
        Err(MqEntryError::ReconcileRequired(pr_number))
    }

    fn record_seen_head(&mut self, pr: u64, sha: &str) {
        let cur = self.current_head.get(&pr).map(String::as_str);
        let list = self.seen_heads.entry(pr).or_default();
        if let Some(pos) = list.iter().position(|s| s == sha) {
            list.remove(pos);
            list.push(sha.to_owned());
            return;
        }
        if list.len() >= MAX_SEEN_HEADS_PER_PR {
            let evict_idx = list
                .iter()
                .position(|s| cur != Some(s.as_str()))
                .unwrap_or(0);
            list.remove(evict_idx);
        }
        list.push(sha.to_owned());
    }

    fn has_seen_head(&self, pr: u64, sha: &str) -> bool {
        self.seen_heads
            .get(&pr)
            .is_some_and(|list| list.iter().any(|s| s == sha))
    }

    fn is_divergent_sync(&self, pr: u64, cur: &str, before: Option<&str>, new_head: &str) -> bool {
        before != Some(cur) || self.has_seen_head(pr, new_head)
    }

    fn record_sync_pair(&mut self, pr: u64, before: Option<&str>, new_head: &str) {
        if let Some(b) = before {
            self.record_seen_head(pr, b);
        }
        self.record_seen_head(pr, new_head);
    }

    fn apply_synchronize(
        &mut self,
        pr_number: u64,
        before_sha: Option<&str>,
        new_head_sha: String,
    ) -> Result<(), MqEntryError> {
        if new_head_sha.trim().is_empty() {
            if self.is_tracked(pr_number) {
                let _ = self.mark_reconcile_required(pr_number);
            }
            return Err(MqEntryError::EmptyHeadSha(pr_number));
        }
        if self.is_closed(pr_number) {
            return Ok(());
        }
        let cur = self.current_head.get(&pr_number).map(String::as_str);
        let non_blank_before = before_sha.filter(|b| !b.trim().is_empty());
        if self.reconcile_required.contains(&pr_number) {
            self.record_sync_pair(pr_number, non_blank_before, &new_head_sha);
            return Err(MqEntryError::ReconcileRequired(pr_number));
        }
        if let Some(c) = cur {
            if c == new_head_sha && non_blank_before.is_none_or(|b| b == c) {
                return Ok(());
            }
            if self.is_divergent_sync(pr_number, c, non_blank_before, &new_head_sha) {
                self.record_sync_pair(pr_number, non_blank_before, &new_head_sha);
                return self.mark_reconcile_required(pr_number);
            }
        }
        self.check_pr_capacity(pr_number)?;
        self.record_sync_pair(pr_number, non_blank_before, &new_head_sha);
        self.advance_current_head(pr_number, new_head_sha);
        Ok(())
    }

    fn apply_reconcile_head(
        &mut self,
        pr_number: u64,
        authoritative_head_sha: String,
    ) -> Result<(), MqEntryError> {
        if self.is_closed(pr_number) {
            return Err(MqEntryError::PrClosed(pr_number));
        }
        if authoritative_head_sha.trim().is_empty() {
            return Err(MqEntryError::EmptyHeadSha(pr_number));
        }
        self.check_pr_capacity(pr_number)?;
        self.reconcile_required.remove(&pr_number);
        self.advance_current_head(pr_number, authoritative_head_sha);
        Ok(())
    }

    fn apply_reopen_pr(
        &mut self,
        pr_number: u64,
        authoritative_head_sha: String,
    ) -> Result<(), MqEntryError> {
        if !self.is_closed(pr_number) {
            return Err(MqEntryError::PrNotClosed(pr_number));
        }
        if authoritative_head_sha.trim().is_empty() {
            return Err(MqEntryError::EmptyHeadSha(pr_number));
        }
        self.check_pr_capacity(pr_number)?;
        self.closed_prs.retain(|&p| p != pr_number);
        self.reconcile_required.remove(&pr_number);
        self.advance_current_head(pr_number, authoritative_head_sha);
        Ok(())
    }

    fn advance_current_head(&mut self, pr_number: u64, new_head_sha: String) {
        self.record_seen_head(pr_number, &new_head_sha);
        self.current_head.insert(pr_number, new_head_sha.clone());
        if self
            .entries
            .get(&pr_number)
            .is_some_and(|e| e.head_sha != new_head_sha)
        {
            self.entries.remove(&pr_number);
            self.bump_epoch();
        }
    }

    fn apply_eject(&mut self, pr_number: u64) {
        if self.entries.remove(&pr_number).is_some() {
            self.bump_epoch();
        }
    }

    fn apply_base_pushed(&mut self, new_base_sha: String) {
        if new_base_sha.trim().is_empty() {
            return;
        }
        if self.base_sha != new_base_sha {
            self.base_sha = new_base_sha;
            self.bump_epoch();
        }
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
#[path = "mq_state_tests.rs"]
mod tests;
