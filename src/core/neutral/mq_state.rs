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
}

impl fmt::Display for MqEntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingReceipt(pr) => write!(f, "PR #{pr} missing prah-quorum receipt (N23)"),
            Self::WaivedReceipt(pr) => write!(f, "PR #{pr} has waived quorum receipt (N23)"),
            Self::InsufficientLanes { pr, lanes } => {
                write!(
                    f,
                    "PR #{pr} has {lanes} distinct quorum lanes (< 3 required)"
                )
            }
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
        }
    }
}

impl std::error::Error for MqEntryError {}

fn is_valid_ticket_id(ticket: &str) -> bool {
    let digits = ticket
        .strip_prefix("PMAT-")
        .or_else(|| ticket.strip_prefix('#'));
    digits.is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

fn norm_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// Validate the merge-queue subset of release gate E (N23 / C-25):
/// valid `Pmat-Ticket` id (`PMAT-<n>` or `#<n>`), unwaived quorum receipt,
/// `>= 3` distinct non-empty lane models, non-empty `author_model` excluded
/// from all lanes (case- and whitespace-normalized), and `reviewed_sha == head_sha`
/// with a non-empty `head_sha`.
/// Full gate E checks (per-claim judges/refuters, evidence files, override-key scan)
/// remain enforced at release time.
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
    // An empty head names no commit, so an equally empty `reviewed_sha` binds nothing.
    if head_sha.trim().is_empty() || r.reviewed_sha != head_sha {
        return Err(MqEntryError::StaleReceiptSha {
            pr,
            head: head_sha.to_owned(),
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
        before_sha: Option<String>,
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
///
/// Note: N22 hotfix authorization is evaluated against `hotfix_actors` at fold time
/// (case-insensitive GitHub login match). Snapshots serialize cleanly via `serde`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeQueueState {
    pub repo: String,
    pub base_sha: String,
    hotfix_actors: BTreeSet<String>,
    hotfix_denials: Vec<(u64, String)>,
    batch_epoch: u64,
    entries: BTreeMap<u64, MqEntry>,
    latest_head: BTreeMap<u64, String>,
    synced_head: BTreeMap<u64, String>,
    retired_shas: BTreeMap<u64, BTreeSet<String>>,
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
            hotfix_actors: hotfix_actors.iter().map(|s| norm_id(s)).collect(),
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

    /// Fold one webhook event into queue state (enforcing N22 hotfix actor & N23/C-25 entry gate).
    ///
    /// Precondition: events arrive in per-PR order and exact replays are already dropped by the
    /// puller's seen-delivery journal (FJ-SERVERLESS-001 §2.1, "Replay"; C-02/C-04). The fold
    /// carries no delivery id, so it cannot tell a replayed `Synchronize` from a repeated push.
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
            } => {
                self.apply_synchronize(pr_number, before_sha.as_deref(), new_head_sha);
                Ok(())
            }
            MqEvent::Eject { pr_number } => {
                self.apply_eject(pr_number);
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
        let stale_retired = self
            .retired_shas
            .get(&pr)
            .is_some_and(|set| set.contains(&entry.head_sha));
        let stale_before_first = !self.entries.contains_key(&pr)
            && self
                .synced_head
                .get(&pr)
                .is_some_and(|s| s != &entry.head_sha);
        if stale_retired || stale_before_first {
            let latest = self
                .latest_head
                .get(&pr)
                .or_else(|| self.synced_head.get(&pr))
                .cloned()
                .unwrap_or_default();
            return Err(MqEntryError::StaleHeadSha {
                pr,
                submitted: entry.head_sha,
                latest,
            });
        }
        if let Err(err) = validate_entry_gate(&entry) {
            if self.entries.remove(&pr).is_some() {
                self.batch_epoch += 1;
            }
            return Err(err);
        }
        let prev = self.entries.get(&pr).cloned();
        let same_head = prev.as_ref().is_some_and(|p| p.head_sha == entry.head_sha);
        entry.priority = self.resolve_priority(
            pr,
            requested_hotfix_by,
            same_head
                .then(|| prev.as_ref().map(|p| p.priority))
                .flatten(),
        );
        self.insert_entry(entry, prev, same_head);
        Ok(())
    }

    fn insert_entry(&mut self, mut entry: MqEntry, prev: Option<MqEntry>, same_head: bool) {
        let pr = entry.pr_number;
        if let Some(prev) = prev {
            if same_head {
                entry.enqueued_seq = prev.enqueued_seq;
                if prev.priority != entry.priority {
                    self.batch_epoch += 1;
                }
            } else {
                entry.enqueued_seq = self.alloc_seq();
                self.batch_epoch += 1;
            }
        } else {
            entry.enqueued_seq = self.alloc_seq();
            if entry.priority == MqPriority::Hotfix {
                self.batch_epoch += 1;
            }
        }
        if let Some(prev_latest) = self.latest_head.get(&pr) {
            if prev_latest != &entry.head_sha {
                self.retired_shas
                    .entry(pr)
                    .or_default()
                    .insert(prev_latest.clone());
            }
        }
        self.latest_head.insert(pr, entry.head_sha.clone());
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
                let record = (pr, norm_id(&actor));
                if !self.hotfix_denials.contains(&record) {
                    self.hotfix_denials.push(record);
                }
                existing_priority.unwrap_or(MqPriority::Normal)
            }
            None => existing_priority.unwrap_or(MqPriority::Normal),
        }
    }

    fn alloc_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        seq
    }

    fn apply_synchronize(
        &mut self,
        pr_number: u64,
        before_sha: Option<&str>,
        new_head_sha: String,
    ) {
        let is_retired = self
            .retired_shas
            .get(&pr_number)
            .is_some_and(|set| set.contains(&new_head_sha));
        let matches_before = before_sha.is_some()
            && self.latest_head.get(&pr_number).map(String::as_str) == before_sha;
        if is_retired && !matches_before {
            return;
        }
        if is_retired && matches_before {
            if let Some(set) = self.retired_shas.get_mut(&pr_number) {
                set.remove(&new_head_sha);
            }
        }
        if let Some(prev_head) = self.latest_head.get(&pr_number) {
            if prev_head != &new_head_sha {
                self.retired_shas
                    .entry(pr_number)
                    .or_default()
                    .insert(prev_head.clone());
            }
        }
        self.latest_head.insert(pr_number, new_head_sha.clone());
        self.synced_head.insert(pr_number, new_head_sha.clone());
        if let Some(e) = self.entries.get(&pr_number) {
            if e.head_sha != new_head_sha {
                self.entries.remove(&pr_number);
                self.batch_epoch += 1;
            }
        }
    }

    fn apply_eject(&mut self, pr_number: u64) {
        if self.entries.remove(&pr_number).is_some() {
            self.batch_epoch += 1;
        }
    }

    fn apply_base_pushed(&mut self, new_base_sha: String) {
        if self.base_sha != new_base_sha {
            self.base_sha = new_base_sha;
            self.batch_epoch += 1;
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
