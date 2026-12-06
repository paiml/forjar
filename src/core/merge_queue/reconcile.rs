//! Pure serial merge-queue reconciler and shadow-window verifier.

use super::types::{
    PrSnapshot, QueuePolicy, QueueState, ReconcilePlan, ShadowCheckResult, ShadowLedgerEntry,
};

/// Compute the deterministic merge-queue reconcile plan for one tick.
pub fn reconcile(_policy: &QueuePolicy, _state: &QueueState, _prs: &[PrSnapshot]) -> ReconcilePlan {
    unimplemented!("red-phase stub")
}

/// Verify that a shadow ledger satisfies the soak duration with zero faults.
pub fn verify_shadow_window(_entries: &[ShadowLedgerEntry], _min_secs: u64) -> ShadowCheckResult {
    unimplemented!("red-phase stub")
}
