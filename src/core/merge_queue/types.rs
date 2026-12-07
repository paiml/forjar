//! Pure data types for the serial merge queue + auto-arm reconciler engine.
//!
//! Zero I/O, zero network, zero side effects.

use crate::core::error::ForjarError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_one() -> usize {
    1
}

fn default_true() -> bool {
    true
}

/// A pinned trusted bot account allowed to emit review verdict receipts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrustedPoster {
    pub login: String,
    pub id: u64,
    #[serde(default = "default_true")]
    pub is_bot: bool,
}

/// Merge queue reconciliation policy loaded from YAML/JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueuePolicy {
    /// Maximum concurrently in-flight / armed PRs (default 1: strict serial).
    #[serde(default = "default_one")]
    pub max_in_flight: usize,
    /// Maximum PRs per merge batch (default 1, validated 1..=4).
    #[serde(default = "default_one")]
    pub max_batch: usize,
    /// Shadow mode records planned actions without authorizing live mutations.
    #[serde(default = "default_true")]
    pub shadow: bool,
    /// Pinned trusted bot identities permitted to author verdict receipts.
    #[serde(default)]
    pub trusted_posters: Vec<TrustedPoster>,
    /// Require a distinct Neon lane PASS on gate-path PRs (default true).
    #[serde(default = "default_true")]
    pub require_neon_on_gate_path: bool,
}

impl Default for QueuePolicy {
    fn default() -> Self {
        Self {
            max_in_flight: 1,
            max_batch: 1,
            shadow: true,
            trusted_posters: Vec::new(),
            require_neon_on_gate_path: true,
        }
    }
}

impl QueuePolicy {
    /// Validate policy invariants, failing closed on out-of-range caps.
    pub fn validate(&self) -> Result<(), ForjarError> {
        if self.max_in_flight == 0 {
            return Err(ForjarError::validation(
                "invalid_policy: max_in_flight must be >= 1",
            ));
        }
        if self.max_batch == 0 || self.max_batch > 4 {
            return Err(ForjarError::validation(format!(
                "invalid_policy: max_batch must be in 1..=4, got {}",
                self.max_batch
            )));
        }
        Ok(())
    }
}

/// Observed CI health of the target base branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BaseState {
    Green,
    Red,
    Unmeasured,
}

/// Observed CI check state on a PR head commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Green,
    Red,
    Pending,
    Unmeasured,
}

/// A comment observed on a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotComment {
    pub author_login: String,
    pub author_id: u64,
    pub is_bot: bool,
    pub created_at_epoch: u64,
    pub body: String,
}

/// Snapshot of a single open PR at a reconcile tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrSnapshot {
    pub number: u64,
    pub head_sha: String,
    pub base_ref: String,
    #[serde(default)]
    pub draft: bool,
    pub mergeable: bool,
    #[serde(default)]
    pub behind_base: bool,
    pub checks: CheckState,
    #[serde(default)]
    pub armed: bool,
    #[serde(default)]
    pub gate_path: bool,
    #[serde(default)]
    pub authoring_lanes: Vec<String>,
    #[serde(default)]
    pub comments: Vec<BotComment>,
    #[serde(default)]
    pub hold: bool,
    #[serde(default)]
    pub main_red_fix: bool,
    pub created_at_epoch: u64,
}

/// Repository-level merge queue state at one reconcile tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueState {
    pub repo: String,
    pub base_state: BaseState,
    #[serde(default)]
    pub in_flight_pr: Option<u64>,
    pub now_epoch: u64,
}

/// Combined JSON input accepted on stdin by `forjar merge-queue reconcile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueInput {
    pub state: QueueState,
    #[serde(default)]
    pub prs: Vec<PrSnapshot>,
}

/// Parsed verdict emitted by a trusted review lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
}

/// A single validated receipt parsed from a trusted bot comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedReceipt {
    pub lane: String,
    pub head_sha: String,
    pub verdict: Verdict,
    pub created_at_epoch: u64,
}

/// Aggregated receipt evaluation outcome for one PR at its current head SHA.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptEvaluation {
    pub valid: bool,
    pub active_verdicts: BTreeMap<String, Verdict>,
    pub non_author_passes: Vec<String>,
    pub neon_passes: Vec<String>,
    pub uncleared_fails: Vec<String>,
    pub reason: Option<String>,
}

/// One deterministic action emitted by the reconciler for a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ReconcileAction {
    UpdateBranch {
        pr: u64,
        expected_head_sha: String,
    },
    Arm {
        pr: u64,
        expected_head_sha: String,
        reason: String,
    },
    Disarm {
        pr: u64,
        reason: String,
    },
    WaitInFlight {
        pr: u64,
        blocking_pr: u64,
    },
    Hold {
        pr: u64,
        reason: String,
    },
    Noop {
        pr: u64,
        reason: String,
    },
}

/// Deterministic plan emitted by [`crate::core::merge_queue::reconcile`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcilePlan {
    pub repo: String,
    pub shadow: bool,
    pub base_state: BaseState,
    pub in_flight_pr: Option<u64>,
    pub actions: Vec<ReconcileAction>,
    #[serde(default)]
    pub faults: Vec<String>,
    #[serde(default)]
    pub serial_violation: bool,
}

impl ReconcilePlan {
    /// Convert this plan into an append-only shadow ledger entry.
    pub fn to_ledger_entry(&self, ts_epoch: u64) -> ShadowLedgerEntry {
        ShadowLedgerEntry {
            ts_epoch,
            repo: self.repo.clone(),
            shadow: self.shadow,
            base_state: self.base_state,
            in_flight_pr: self.in_flight_pr,
            actions: self.actions.clone(),
            faults: self.faults.clone(),
            serial_violation: self.serial_violation,
        }
    }
}

/// One JSONL record appended to the merge-queue shadow ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShadowLedgerEntry {
    pub ts_epoch: u64,
    pub repo: String,
    pub shadow: bool,
    pub base_state: BaseState,
    pub in_flight_pr: Option<u64>,
    pub actions: Vec<ReconcileAction>,
    #[serde(default)]
    pub faults: Vec<String>,
    #[serde(default)]
    pub serial_violation: bool,
}

/// Verdict returned by [`crate::core::merge_queue::verify_shadow_window`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShadowCheckResult {
    pub passed: bool,
    pub entry_count: usize,
    pub span_secs: u64,
    pub min_secs: u64,
    pub reasons: Vec<String>,
}
