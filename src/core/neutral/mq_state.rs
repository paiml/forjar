//! FJ-SERVERLESS-001 M03: merge queue state fold from webhook events, priority-then-FIFO
//! ordering, N22 hotfix-actor guard, and N23/C-25 quorum-receipt + `Pmat-Ticket:` entry gate.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[path = "mq_state_snapshot.rs"]
mod snapshot;
#[path = "mq_state_types.rs"]
mod types;

pub use snapshot::MqSnapshotError;
use types::norm_id;
pub use types::{validate_entry_gate, MqEntry, MqEntryError, MqEvent, MqPriority, QuorumReceipt};

/// Maximum authorized hotfix actors retained in queue state.
pub const MAX_HOTFIX_ACTORS: usize = 64;

/// Maximum retained unauthorized-hotfix audit records (FIFO eviction).
pub const MAX_HOTFIX_DENIALS: usize = 256;

/// Maximum retained retired head SHAs per pull request (FIFO eviction).
pub const MAX_RETIRED_SHAS_PER_PR: usize = 64;

/// Maximum active or tracked pull requests retained in queue state.
pub const MAX_TRACKED_PRS: usize = 1024;

/// Event-sourced per-repository merge queue state (§8.1).
///
/// Deserialization validates every queued entry against [`validate_entry_gate`],
/// normalizes `hotfix_actors` and `hotfix_denials`, checks `next_seq` / uniqueness
/// invariants, and enforces all collection bounds (fail-closed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "snapshot::RawMergeQueueState")]
pub struct MergeQueueState {
    pub repo: String,
    pub base_sha: String,
    hotfix_actors: BTreeSet<String>,
    hotfix_denials: Vec<(u64, String)>,
    batch_epoch: u64,
    entries: BTreeMap<u64, MqEntry>,
    latest_head: BTreeMap<u64, String>,
    synced_head: BTreeMap<u64, String>,
    retired_shas: BTreeMap<u64, Vec<String>>,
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
            hotfix_actors: hotfix_actors
                .iter()
                .map(|s| norm_id(s))
                .filter(|s| !s.is_empty())
                .take(MAX_HOTFIX_ACTORS)
                .collect(),
            hotfix_denials: Vec::new(),
            batch_epoch: 0,
            entries: BTreeMap::new(),
            latest_head: BTreeMap::new(),
            synced_head: BTreeMap::new(),
            retired_shas: BTreeMap::new(),
            next_seq: 1,
        }
    }

    pub fn batch_epoch(&self) -> u64 {
        self.batch_epoch
    }

    pub fn hotfix_denials(&self) -> &[(u64, String)] {
        &self.hotfix_denials
    }

    /// Remove a PR from the queue and prune all per-PR tracking metadata.
    ///
    /// No tombstone is retained so closed/merged PRs do not consume the `MAX_TRACKED_PRS`
    /// cap; callers must not enqueue closed PRs (live open-state verification is enforced
    /// against GitHub when building/pushing batches).
    pub fn prune_pr(&mut self, pr_number: u64) {
        if self.entries.remove(&pr_number).is_some() {
            self.bump_epoch();
        }
        self.latest_head.remove(&pr_number);
        self.synced_head.remove(&pr_number);
        self.retired_shas.remove(&pr_number);
        self.hotfix_denials.retain(|(pr, _)| *pr != pr_number);
    }

    fn bump_epoch(&mut self) {
        self.batch_epoch = self.batch_epoch.saturating_add(1);
    }

    /// Fold one webhook or reconciler event into queue state.
    ///
    /// Preconditions (FJ-SERVERLESS-001 §2.1):
    /// - Webhook events arrive in per-PR order with exact replays dropped by the puller's
    ///   seen-delivery journal; `ReconcileHead` is invoked only from an authoritative GitHub
    ///   API read-back ordered after missed/out-of-order webhooks.
    /// - `MAX_RETIRED_SHAS_PER_PR` (64) is a bounded FIFO freshness window per open PR.
    /// - N22 hotfix authorization runs only after `validate_entry_gate` passes, and a new
    ///   commit head resets priority to `Normal` unless re-authorized for the new head.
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
        if let Err(err) = validate_entry_gate(&entry) {
            self.handle_rejected_enqueue(pr, &entry.head_sha);
            return Err(err);
        }
        self.check_pr_capacity(pr)?;
        let prev = self.entries.get(&pr).cloned();
        let same_head = prev.as_ref().is_some_and(|p| p.head_sha == entry.head_sha);
        let existing_priority = same_head
            .then(|| prev.as_ref().map(|p| p.priority))
            .flatten();
        entry.priority = self.resolve_priority(pr, requested_hotfix_by, existing_priority);
        self.insert_entry(entry, prev, same_head);
        Ok(())
    }

    fn check_enqueue_freshness(&self, pr: u64, head_sha: &str) -> Result<(), MqEntryError> {
        let stale_retired = self.is_retired(pr, head_sha);
        let stale_before_first = !self.entries.contains_key(&pr)
            && self
                .synced_head
                .get(&pr)
                .is_some_and(|s| s.as_str() != head_sha);
        if stale_retired || stale_before_first {
            let latest = self
                .latest_head
                .get(&pr)
                .or_else(|| self.synced_head.get(&pr))
                .cloned()
                .unwrap_or_default();
            return Err(MqEntryError::StaleHeadSha {
                pr,
                submitted: head_sha.to_owned(),
                latest,
            });
        }
        Ok(())
    }

    fn handle_rejected_enqueue(&mut self, pr: u64, head_sha: &str) {
        if head_sha.trim().is_empty() {
            return;
        }
        if self.entries.remove(&pr).is_some() {
            self.bump_epoch();
        }
        if self.check_pr_capacity(pr).is_ok() {
            self.record_head_advance(pr, head_sha);
            self.synced_head.remove(&pr);
        }
    }

    fn insert_entry(&mut self, mut entry: MqEntry, prev: Option<MqEntry>, same_head: bool) {
        let pr = entry.pr_number;
        match prev {
            Some(prev) if same_head => {
                entry.enqueued_seq = prev.enqueued_seq;
                if prev.priority != entry.priority {
                    self.bump_epoch();
                }
            }
            Some(_) => {
                entry.enqueued_seq = self.alloc_seq();
                self.bump_epoch();
            }
            None => {
                entry.enqueued_seq = self.alloc_seq();
                if entry.priority == MqPriority::Hotfix {
                    self.bump_epoch();
                }
            }
        }
        self.record_head_advance(pr, &entry.head_sha);
        self.synced_head.remove(&pr);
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
        let record = (pr, norm_id(actor));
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

    fn record_head_advance(&mut self, pr: u64, new_head: &str) {
        if let Some(prev_latest) = self.latest_head.get(&pr).cloned() {
            if prev_latest != new_head {
                self.retire_sha(pr, prev_latest);
            }
        }
        self.latest_head.insert(pr, new_head.to_owned());
    }

    fn tracked_pr_count(&self) -> usize {
        let mut prs: BTreeSet<u64> = self.entries.keys().copied().collect();
        prs.extend(self.latest_head.keys().copied());
        prs.extend(self.synced_head.keys().copied());
        prs.extend(self.retired_shas.keys().copied());
        prs.len()
    }

    fn is_tracked(&self, pr: u64) -> bool {
        self.entries.contains_key(&pr)
            || self.latest_head.contains_key(&pr)
            || self.synced_head.contains_key(&pr)
            || self.retired_shas.contains_key(&pr)
    }

    /// Fail closed rather than silently evicting open PRs and dropping their C-18
    /// `retired_shas` / `synced_head` / hotfix-denial records. Callers free closed
    /// or merged PRs explicitly via [`MqEvent::PrClosed`] / [`Self::prune_pr`].
    fn check_pr_capacity(&self, pr: u64) -> Result<(), MqEntryError> {
        if self.is_tracked(pr) || self.tracked_pr_count() < MAX_TRACKED_PRS {
            return Ok(());
        }
        Err(MqEntryError::QueueFull {
            pr,
            max: MAX_TRACKED_PRS,
        })
    }

    fn alloc_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        seq
    }

    fn apply_synchronize(
        &mut self,
        pr_number: u64,
        before_sha: Option<&str>,
        new_head_sha: String,
    ) -> Result<(), MqEntryError> {
        if new_head_sha.trim().is_empty() {
            return Ok(());
        }
        let retired = self.is_retired(pr_number, &new_head_sha);
        let matches_before = before_sha.is_some()
            && self.latest_head.get(&pr_number).map(String::as_str) == before_sha;
        if retired && !matches_before {
            return Ok(());
        }
        self.check_pr_capacity(pr_number)?;
        if retired {
            self.unretire_sha(pr_number, &new_head_sha);
        }
        self.update_synced_head(pr_number, new_head_sha);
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
        self.unretire_sha(pr_number, &authoritative_head_sha);
        self.update_synced_head(pr_number, authoritative_head_sha);
        Ok(())
    }

    fn unretire_sha(&mut self, pr_number: u64, sha: &str) {
        if let Some(list) = self.retired_shas.get_mut(&pr_number) {
            list.retain(|s| s != sha);
        }
    }

    fn update_synced_head(&mut self, pr_number: u64, new_head_sha: String) {
        self.record_head_advance(pr_number, &new_head_sha);
        self.synced_head.insert(pr_number, new_head_sha.clone());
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
#[path = "mq_state_snapshot_tests.rs"]
mod snapshot_tests;
#[cfg(test)]
#[path = "mq_state_tests.rs"]
mod tests;
