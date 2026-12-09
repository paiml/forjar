//! FJ-SERVERLESS-001 M07: head-moved invalidation (C-18), external base-move invalidation,
//! bounded flake retry, and bounded speculative batching (`speculation_depth` in `1..=4`, N19),
//! verified with injected head-moved events across `Formed`, `Testing`, `ReadyToPush`,
//! post-`RetryFlake` `Testing`, and non-front speculative batches.
//!
//! Call-order and model preconditions:
//! - Callers must read authoritative PR head SHAs immediately before [`SpeculativeTrain::schedule_batch`]
//!   and before pushing (unscheduled PR webhooks are ignored by [`SpeculativeTrain::on_head_moved`]).
//! - After the train's own push succeeds, the driver must call
//!   [`SpeculativeTrain::complete_batch`] BEFORE replaying the resulting `push`
//!   ([`SpeculativeTrain::on_base_moved`]) or `pull_request.closed` ([`SpeculativeTrain::on_pr_closed`])
//!   webhooks, and before the next batch completes; reversed or delayed base webhooks conservatively
//!   invalidate the active train (and make an uncompleted `complete_batch` return
//!   [`SpeculationError::NotPushable`]).
//! - [`SpeculativeTrain::on_base_moved`] checks only `new_base_sha == front.parent_sha` (no git
//!   ancestry or fast-forward check is performed here); any differing SHA invalidates the active train.
//! - If an out-of-order older `on_head_moved` webhook pins a stale SHA and causes `schedule_batch`
//!   to return [`SpeculationError::StaleHead`], callers resync by invoking
//!   `on_head_moved(pr, authoritative_sha)` from a live GitHub API read.
//! - [`SpeculationError::PrAlreadyCompleted`] is enforced within the `MAX_RETAINED_BATCHES` (256)
//!   FIFO history window; beyond eviction, callers rely on live GitHub open-PR checks.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Maximum speculation depth allowed by N19.
pub const MAX_SPECULATION_DEPTH: usize = 4;

/// Maximum completed/invalidated historical batches retained in memory (FIFO eviction).
pub const MAX_RETAINED_BATCHES: usize = 256;

/// Maximum PR entries retained in `live_heads` (fail-closed for new scheduled PRs at capacity).
pub const MAX_LIVE_HEADS: usize = 1024;

/// Pipeline phase at which a head-moved or flake event can occur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchPhase {
    Formed,
    Testing,
    ReadyToPush,
}

/// One speculative batch slot in the merge train.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeculativeBatch {
    pub batch_id: u64,
    pub parent_sha: String,
    pub prs: Vec<(u64, String)>,
    pub phase: BatchPhase,
    pub flake_retries: u32,
    pub invalidated: bool,
    pub completed: bool,
}

/// Action returned when handling a batch failure or injected event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainAction {
    RetryFlake {
        batch_id: u64,
        attempt: u32,
    },
    EscalateToBisect {
        batch_id: u64,
        invalidated_ids: Vec<u64>,
    },
    InvalidatedBatches {
        batch_ids: Vec<u64>,
    },
    NoOp,
}

/// Typed errors for M07 speculative train scheduling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeculationError {
    InvalidDepth(usize),
    DepthCapReached {
        cap: usize,
    },
    EmptyBatch,
    BlankSha,
    DuplicatePr(u64),
    PrAlreadyCompleted(u64),
    LiveHeadsCapReached {
        cap: usize,
    },
    BatchIdExhausted,
    StaleHead {
        pr: u64,
        submitted: String,
        live: String,
    },
    BatchNotFound(u64),
    BatchInvalidated(u64),
    BatchCompleted(u64),
    NotPushable(u64),
}

impl fmt::Display for SpeculationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDepth(d) => {
                write!(
                    f,
                    "speculation_depth {d} must be in 1..={MAX_SPECULATION_DEPTH}"
                )
            }
            Self::DepthCapReached { cap } => write!(f, "speculation depth cap ({cap}) reached"),
            Self::EmptyBatch => write!(f, "cannot schedule empty speculative batch"),
            Self::BlankSha => write!(f, "parent_sha and PR head SHAs must be non-blank"),
            Self::DuplicatePr(pr) => write!(f, "duplicate or already-active PR #{pr}"),
            Self::PrAlreadyCompleted(pr) => {
                write!(f, "PR #{pr} already completed in a retained batch")
            }
            Self::LiveHeadsCapReached { cap } => {
                write!(f, "live_heads capacity ({cap}) reached; retire closed PRs")
            }
            Self::BatchIdExhausted => write!(f, "speculative batch_id sequence exhausted"),
            Self::StaleHead {
                pr,
                submitted,
                live,
            } => {
                write!(
                    f,
                    "PR #{pr} stale head '{submitted}' != live '{live}' (C-18)"
                )
            }
            Self::BatchNotFound(id) => write!(f, "speculative batch #{id} not found"),
            Self::BatchInvalidated(id) => {
                write!(f, "speculative batch #{id} was invalidated (C-18)")
            }
            Self::BatchCompleted(id) => write!(f, "speculative batch #{id} already completed"),
            Self::NotPushable(id) => {
                write!(
                    f,
                    "speculative batch #{id} is not the front ReadyToPush batch"
                )
            }
        }
    }
}

impl std::error::Error for SpeculationError {}

/// Speculative merge-train scheduler enforcing N19 depth caps, bounded flake retries,
/// and cascading C-18 invalidation whenever a tracked PR head moves, a PR closes,
/// or base advances externally.
#[derive(Debug, Clone)]
pub struct SpeculativeTrain {
    depth_cap: usize,
    max_flake_retries: u32,
    next_id: u64,
    batches: Vec<SpeculativeBatch>,
    live_heads: BTreeMap<u64, String>,
    /// PRs whose tracked head moved via `on_head_moved` and must stay pinned in `live_heads`
    /// across invalidation and history eviction until merged or retired via `on_pr_closed`.
    head_moved_prs: BTreeSet<u64>,
}

impl SpeculativeTrain {
    pub fn new(depth_cap: usize, max_flake_retries: u32) -> Result<Self, SpeculationError> {
        if depth_cap == 0 || depth_cap > MAX_SPECULATION_DEPTH {
            return Err(SpeculationError::InvalidDepth(depth_cap));
        }
        Ok(Self {
            depth_cap,
            max_flake_retries,
            next_id: 1,
            batches: Vec::new(),
            live_heads: BTreeMap::new(),
            head_moved_prs: BTreeSet::new(),
        })
    }

    fn is_active(b: &SpeculativeBatch) -> bool {
        !b.invalidated && !b.completed
    }

    fn is_invalid_sha(sha: &str) -> bool {
        sha.trim().is_empty() || sha.trim() != sha
    }

    /// Schedule a new speculative batch on top of `parent_sha`.
    /// Rejects empty batches, blank SHAs, duplicate/active PRs, retained completed PRs
    /// (within `MAX_RETAINED_BATCHES`), stale heads (C-18), `live_heads` cap overflow,
    /// batch ID exhaustion, and depth cap before mutating any state.
    pub fn schedule_batch(
        &mut self,
        parent_sha: impl Into<String>,
        prs: Vec<(u64, String)>,
    ) -> Result<u64, SpeculationError> {
        let parent_sha = parent_sha.into();
        if prs.is_empty() {
            return Err(SpeculationError::EmptyBatch);
        }
        if Self::is_invalid_sha(&parent_sha) {
            return Err(SpeculationError::BlankSha);
        }
        let active_count = self.batches.iter().filter(|b| Self::is_active(b)).count();
        if active_count >= self.depth_cap {
            return Err(SpeculationError::DepthCapReached {
                cap: self.depth_cap,
            });
        }
        self.validate_schedule_prs(&prs)?;
        let new_live_count = prs
            .iter()
            .filter(|(pr, _)| !self.live_heads.contains_key(pr))
            .count();
        if self.live_heads.len().saturating_add(new_live_count) > MAX_LIVE_HEADS {
            return Err(SpeculationError::LiveHeadsCapReached {
                cap: MAX_LIVE_HEADS,
            });
        }
        let id = self.next_id;
        let next_id = id
            .checked_add(1)
            .ok_or(SpeculationError::BatchIdExhausted)?;
        for (pr, sha) in &prs {
            self.live_heads.entry(*pr).or_insert_with(|| sha.clone());
        }
        self.next_id = next_id;
        self.batches.push(SpeculativeBatch {
            batch_id: id,
            parent_sha,
            prs,
            phase: BatchPhase::Formed,
            flake_retries: 0,
            invalidated: false,
            completed: false,
        });
        self.prune_inactive_batches();
        Ok(id)
    }

    fn prune_inactive_batches(&mut self) {
        while self.batches.len() > MAX_RETAINED_BATCHES {
            let Some(idx) = self.batches.iter().position(|b| !Self::is_active(b)) else {
                break;
            };
            self.batches.remove(idx);
        }
    }

    fn release_unmoved_live_heads(&mut self, prs: &[u64]) {
        for &pr in prs {
            if !self.head_moved_prs.contains(&pr) && !self.pr_in_active_batch(pr) {
                self.live_heads.remove(&pr);
            }
        }
    }

    fn pr_in_active_batch(&self, pr_number: u64) -> bool {
        self.batches
            .iter()
            .any(|b| Self::is_active(b) && b.prs.iter().any(|(pr, _)| *pr == pr_number))
    }

    /// Handle a closed/merged PR event: removes `pr_number` from `live_heads` and invalidates
    /// any active batch containing `pr_number` plus all downstream speculative batches.
    ///
    /// For a train merge, call [`Self::complete_batch`] before feeding the resulting close webhook.
    pub fn on_pr_closed(&mut self, pr_number: u64) -> TrainAction {
        self.live_heads.remove(&pr_number);
        self.head_moved_prs.remove(&pr_number);
        let first_hit = self
            .batches
            .iter()
            .position(|b| Self::is_active(b) && b.prs.iter().any(|(pr, _)| *pr == pr_number));
        match first_hit {
            Some(idx) => TrainAction::InvalidatedBatches {
                batch_ids: self.invalidate_from(idx),
            },
            None => TrainAction::NoOp,
        }
    }

    /// Number of PR heads currently tracked in `live_heads`.
    pub fn live_heads_len(&self) -> usize {
        self.live_heads.len()
    }

    fn validate_schedule_prs(&self, prs: &[(u64, String)]) -> Result<(), SpeculationError> {
        let active_prs: BTreeSet<u64> = self
            .batches
            .iter()
            .filter(|b| Self::is_active(b))
            .flat_map(|b| b.prs.iter().map(|(pr, _)| *pr))
            .collect();
        let completed_prs: BTreeSet<u64> = self
            .batches
            .iter()
            .filter(|b| b.completed)
            .flat_map(|b| b.prs.iter().map(|(pr, _)| *pr))
            .collect();
        let mut seen = BTreeSet::new();
        for (pr, sha) in prs {
            self.validate_one_pr(*pr, sha, &mut seen, &active_prs, &completed_prs)?;
        }
        Ok(())
    }

    fn validate_one_pr(
        &self,
        pr: u64,
        sha: &str,
        seen: &mut BTreeSet<u64>,
        active_prs: &BTreeSet<u64>,
        completed_prs: &BTreeSet<u64>,
    ) -> Result<(), SpeculationError> {
        if Self::is_invalid_sha(sha) {
            return Err(SpeculationError::BlankSha);
        }
        if !seen.insert(pr) || active_prs.contains(&pr) {
            return Err(SpeculationError::DuplicatePr(pr));
        }
        if completed_prs.contains(&pr) {
            return Err(SpeculationError::PrAlreadyCompleted(pr));
        }
        if let Some(live) = self.live_heads.get(&pr) {
            if live != sha {
                return Err(SpeculationError::StaleHead {
                    pr,
                    submitted: sha.to_owned(),
                    live: live.clone(),
                });
            }
        }
        Ok(())
    }

    /// Set an active batch's phase (`Formed` / `Testing` / `ReadyToPush`).
    pub fn set_phase(&mut self, batch_id: u64, phase: BatchPhase) -> Result<(), SpeculationError> {
        let b = self
            .batches
            .iter_mut()
            .find(|b| b.batch_id == batch_id)
            .ok_or(SpeculationError::BatchNotFound(batch_id))?;
        if b.invalidated {
            return Err(SpeculationError::BatchInvalidated(batch_id));
        }
        if b.completed {
            return Err(SpeculationError::BatchCompleted(batch_id));
        }
        b.phase = phase;
        Ok(())
    }

    fn invalidate_from(&mut self, start_idx: usize) -> Vec<u64> {
        let mut ids = Vec::new();
        let mut affected_prs = Vec::new();
        for b in &mut self.batches[start_idx..] {
            if Self::is_active(b) {
                b.invalidated = true;
                ids.push(b.batch_id);
                affected_prs.extend(b.prs.iter().map(|(pr, _)| *pr));
            }
        }
        self.release_unmoved_live_heads(&affected_prs);
        ids
    }

    /// Handle a head-moved event for `pr_number` (C-18): ignores unscheduled PRs (so unrelated
    /// repo webhooks cannot fill `live_heads`), updates and pins the tracked head SHA, and
    /// invalidates any active batch containing `pr_number` plus every downstream speculative batch.
    pub fn on_head_moved(
        &mut self,
        pr_number: u64,
        new_head_sha: impl Into<String>,
    ) -> TrainAction {
        let new_sha = new_head_sha.into();
        if Self::is_invalid_sha(&new_sha) {
            return TrainAction::NoOp;
        }
        let Some(live) = self.live_heads.get_mut(&pr_number) else {
            return TrainAction::NoOp;
        };
        if *live == new_sha {
            return TrainAction::NoOp;
        }
        *live = new_sha;
        self.head_moved_prs.insert(pr_number);
        let first_hit = self
            .batches
            .iter()
            .position(|b| Self::is_active(b) && b.prs.iter().any(|(pr, _)| *pr == pr_number));
        match first_hit {
            Some(idx) => TrainAction::InvalidatedBatches {
                batch_ids: self.invalidate_from(idx),
            },
            None => TrainAction::NoOp,
        }
    }

    /// Handle a base-branch push: compares ONLY the front active batch's `parent_sha` against
    /// `new_base_sha` (no ancestry check). Returns `NoOp` when equal; any differing SHA
    /// (including external pushes or delayed older push replays) cascades invalidation across
    /// the active train and releases unmoved PR `live_heads` entries.
    pub fn on_base_moved(&mut self, new_base_sha: &str) -> TrainAction {
        if Self::is_invalid_sha(new_base_sha) {
            return TrainAction::NoOp;
        }
        let Some(idx) = self.batches.iter().position(Self::is_active) else {
            return TrainAction::NoOp;
        };
        if self.batches[idx].parent_sha == new_base_sha {
            return TrainAction::NoOp;
        }
        TrainAction::InvalidatedBatches {
            batch_ids: self.invalidate_from(idx),
        }
    }

    /// Handle a red check on `batch_id`: rejects invalidated or completed batches; retries up to
    /// `max_flake_retries` (returning to `Testing`), then escalates to bisect, cascades
    /// invalidation across speculative children, and releases unmoved PR `live_heads` entries.
    pub fn on_batch_red(&mut self, batch_id: u64) -> Result<TrainAction, SpeculationError> {
        let idx = self
            .batches
            .iter()
            .position(|b| b.batch_id == batch_id)
            .ok_or(SpeculationError::BatchNotFound(batch_id))?;
        if self.batches[idx].invalidated {
            return Err(SpeculationError::BatchInvalidated(batch_id));
        }
        if self.batches[idx].completed {
            return Err(SpeculationError::BatchCompleted(batch_id));
        }
        if self.batches[idx].flake_retries < self.max_flake_retries {
            self.batches[idx].flake_retries += 1;
            self.batches[idx].phase = BatchPhase::Testing;
            return Ok(TrainAction::RetryFlake {
                batch_id,
                attempt: self.batches[idx].flake_retries,
            });
        }
        let invalidated_ids = self.invalidate_from(idx);
        Ok(TrainAction::EscalateToBisect {
            batch_id,
            invalidated_ids,
        })
    }

    /// Return `true` iff `batch_id` is the FIRST active batch, in `ReadyToPush` phase,
    /// and every PR still matches `live_heads` (defensive C-18 check).
    pub fn can_push(&self, batch_id: u64) -> Result<bool, SpeculationError> {
        let b = self
            .batches
            .iter()
            .find(|b| b.batch_id == batch_id)
            .ok_or(SpeculationError::BatchNotFound(batch_id))?;
        if !Self::is_active(b) || b.phase != BatchPhase::ReadyToPush {
            return Ok(false);
        }
        let front_id = self
            .batches
            .iter()
            .find(|x| Self::is_active(x))
            .map(|x| x.batch_id);
        if front_id != Some(batch_id) {
            return Ok(false);
        }
        Ok(b.prs
            .iter()
            .all(|(pr, sha)| self.live_heads.get(pr).is_some_and(|live| live == sha)))
    }

    /// Mark the front `ReadyToPush` batch as completed, freeing its speculation slot and
    /// immediately releasing its merged PRs from `live_heads`.
    ///
    /// Call before replaying the resulting `push` or `pull_request.closed` webhooks.
    pub fn complete_batch(&mut self, batch_id: u64) -> Result<(), SpeculationError> {
        if !self.can_push(batch_id)? {
            return Err(SpeculationError::NotPushable(batch_id));
        }
        let mut merged_prs = Vec::new();
        if let Some(b) = self.batches.iter_mut().find(|b| b.batch_id == batch_id) {
            b.completed = true;
            merged_prs.extend(b.prs.iter().map(|(pr, _)| *pr));
        }
        for pr in merged_prs {
            self.live_heads.remove(&pr);
            self.head_moved_prs.remove(&pr);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "mq_speculation_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mq_speculation_serde_tests.rs"]
mod serde_tests;
