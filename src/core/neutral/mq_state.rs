//! FJ-SERVERLESS-001 M03 (slice 2): merge-queue state fold from webhook and reconciler events,
//! priority-then-FIFO ordering (C-15 / C-17), C-18 head freshness tracking, N22 hotfix-actor
//! authorization, and N23/C-25 entry-gate enforcement.

use crate::core::neutral::mq_state_types::{
    norm_id, validate_entry_gate, MqEntry, MqEntryError, MqEvent, MqPriority,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Maximum authorized hotfix actors retained in queue state.
pub const MAX_HOTFIX_ACTORS: usize = 64;

/// Maximum retained unauthorized-hotfix audit records (FIFO eviction).
pub const MAX_HOTFIX_DENIALS: usize = 256;

/// Maximum retained retired head SHAs per pull request (FIFO eviction, out-of-order sync guard).
pub const MAX_RETIRED_SHAS_PER_PR: usize = 64;

/// Maximum active or tracked pull requests retained in queue state.
pub const MAX_TRACKED_PRS: usize = 1024;

/// Maximum closed-PR tombstones retained to reject late/replayed enqueues after `PrClosed`.
pub const MAX_CLOSED_TOMBSTONES: usize = 1024;

/// Event-sourced per-repository merge queue state (§8.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MergeQueueState {
    pub repo: String,
    pub base_sha: String,
    hotfix_actors: BTreeSet<String>,
    hotfix_denials: Vec<(u64, String)>,
    batch_epoch: u64,
    entries: BTreeMap<u64, MqEntry>,
    current_head: BTreeMap<u64, String>,
    retired_shas: BTreeMap<u64, Vec<String>>,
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
            retired_shas: BTreeMap::new(),
            closed_prs: Vec::new(),
            next_seq: 1,
        })
    }

    /// Generation counter incremented (wrapping on `u64::MAX`) on queue-invalidating state
    /// changes (`Hotfix` preemption, priority change, head update, eject, `PrClosed`, `BasePushed`).
    /// Tail `Normal` appends do not preempt an already-formed front batch and do not bump epoch.
    pub fn batch_epoch(&self) -> u64 {
        self.batch_epoch
    }

    /// Bounded FIFO audit log of unauthorized hotfix requests `(pr_number, normalized_actor)`.
    pub fn hotfix_denials(&self) -> &[(u64, String)] {
        &self.hotfix_denials
    }

    /// Authorized hotfix actors (normalized, deduplicated, capped at [`MAX_HOTFIX_ACTORS`]).
    pub fn hotfix_actors(&self) -> &BTreeSet<String> {
        &self.hotfix_actors
    }

    /// Remove a PR from the active queue, prune its per-PR head tracking (freeing capacity under
    /// [`MAX_TRACKED_PRS`]), preserve bounded [`Self::hotfix_denials`], and record a bounded FIFO
    /// closed tombstone ([`MAX_CLOSED_TOMBSTONES`]) so late/replayed webhooks fail closed with
    /// [`MqEntryError::PrClosed`] until an authoritative [`MqEvent::ReconcileHead`] reopens it.
    pub fn prune_pr(&mut self, pr_number: u64) {
        if self.entries.remove(&pr_number).is_some() {
            self.bump_epoch();
        }
        self.current_head.remove(&pr_number);
        self.retired_shas.remove(&pr_number);
        self.record_closed(pr_number);
    }

    fn record_closed(&mut self, pr_number: u64) {
        if self.closed_prs.contains(&pr_number) {
            return;
        }
        if self.closed_prs.len() >= MAX_CLOSED_TOMBSTONES {
            self.closed_prs.remove(0);
        }
        self.closed_prs.push(pr_number);
    }

    fn is_closed(&self, pr_number: u64) -> bool {
        self.closed_prs.contains(&pr_number)
    }

    fn bump_epoch(&mut self) {
        self.batch_epoch = self.batch_epoch.wrapping_add(1);
    }

    /// Fold one webhook or reconciler event into queue state.
    ///
    /// Invariants (FJ-SERVERLESS-001 §2.1, C-15, C-17, C-18, N22, N23/C-25):
    /// - A tracked PR's live head advances only via [`MqEvent::Synchronize`] or authoritative
    ///   [`MqEvent::ReconcileHead`]; [`MqEvent::Enqueue`] always validates against `current_head`
    ///   so superseded heads remain rejected even beyond the 64-entry `retired_shas` window.
    /// - [`MqEvent::PrClosed`] records a bounded closed tombstone rejecting late/replayed enqueues
    ///   until [`MqEvent::ReconcileHead`] confirms a live reopened head.
    /// - N22 hotfix authorization runs only after freshness, `validate_entry_gate`, capacity, and
    ///   sequence checks all succeed.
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
        let stale_retired = self.is_retired(pr, head_sha);
        let stale_vs_current = self
            .current_head
            .get(&pr)
            .is_some_and(|cur| cur.as_str() != head_sha);
        if stale_retired || stale_vs_current {
            let latest = self.current_head.get(&pr).cloned().unwrap_or_default();
            return Err(MqEntryError::StaleHeadSha {
                pr,
                submitted: head_sha.to_owned(),
                latest,
            });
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

    fn is_retired(&self, pr: u64, sha: &str) -> bool {
        self.retired_shas
            .get(&pr)
            .is_some_and(|list| list.iter().any(|s| s == sha))
    }

    fn retire_sha(&mut self, pr: u64, sha: String) {
        let list = self.retired_shas.entry(pr).or_default();
        if list.iter().any(|s| s == &sha) {
            return;
        }
        if list.len() >= MAX_RETIRED_SHAS_PER_PR {
            list.remove(0);
        }
        list.push(sha);
    }

    fn tracked_pr_count(&self) -> usize {
        let mut prs: BTreeSet<u64> = self.entries.keys().copied().collect();
        prs.extend(self.current_head.keys().copied());
        prs.extend(self.retired_shas.keys().copied());
        prs.len()
    }

    fn is_tracked(&self, pr: u64) -> bool {
        self.entries.contains_key(&pr)
            || self.current_head.contains_key(&pr)
            || self.retired_shas.contains_key(&pr)
    }

    fn check_pr_capacity(&self, pr: u64) -> Result<(), MqEntryError> {
        if self.is_tracked(pr) || self.tracked_pr_count() < MAX_TRACKED_PRS {
            return Ok(());
        }
        Err(MqEntryError::QueueFull {
            pr,
            max: MAX_TRACKED_PRS,
        })
    }

    fn apply_synchronize(
        &mut self,
        pr_number: u64,
        before_sha: Option<&str>,
        new_head_sha: String,
    ) -> Result<(), MqEntryError> {
        if new_head_sha.trim().is_empty() || self.is_closed(pr_number) {
            return Ok(());
        }
        let cur = self.current_head.get(&pr_number).map(String::as_str);
        let non_blank_before = before_sha.filter(|b| !b.trim().is_empty());
        if non_blank_before.is_some_and(|b| cur.is_some_and(|c| c != b)) {
            return Ok(());
        }
        let retired = self.is_retired(pr_number, &new_head_sha);
        if retired && non_blank_before.is_none_or(|b| cur != Some(b)) {
            return Ok(());
        }
        self.check_pr_capacity(pr_number)?;
        if retired {
            self.unretire_sha(pr_number, &new_head_sha);
        }
        if let Some(before) = non_blank_before {
            if before != new_head_sha {
                self.retire_sha(pr_number, before.to_owned());
            }
        }
        self.advance_current_head(pr_number, new_head_sha);
        Ok(())
    }

    fn apply_reconcile_head(
        &mut self,
        pr_number: u64,
        authoritative_head_sha: String,
    ) -> Result<(), MqEntryError> {
        if authoritative_head_sha.trim().is_empty() {
            return Ok(());
        }
        self.check_pr_capacity(pr_number)?;
        self.closed_prs.retain(|&p| p != pr_number);
        self.unretire_sha(pr_number, &authoritative_head_sha);
        self.advance_current_head(pr_number, authoritative_head_sha);
        Ok(())
    }

    fn unretire_sha(&mut self, pr_number: u64, sha: &str) {
        if let Some(list) = self.retired_shas.get_mut(&pr_number) {
            list.retain(|s| s != sha);
        }
    }

    fn advance_current_head(&mut self, pr_number: u64, new_head_sha: String) {
        if let Some(prev) = self.current_head.get(&pr_number).cloned() {
            if prev != new_head_sha {
                self.retire_sha(pr_number, prev);
            }
        }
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
