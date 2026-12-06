//! Serial merge queue + auto-arm reconciler engine (pure, zero-I/O).

pub mod receipts;
pub mod reconcile;
pub mod types;

pub use receipts::{
    evaluate_receipts, is_neon_lane, is_trusted_poster, is_valid_sha40, parse_receipt,
};
pub use reconcile::{reconcile, verify_shadow_window};
pub use types::{
    BaseState, BotComment, CheckState, ParsedReceipt, PrSnapshot, QueueInput, QueuePolicy,
    QueueState, ReceiptEvaluation, ReconcileAction, ReconcilePlan, ShadowCheckResult,
    ShadowLedgerEntry, TrustedPoster, Verdict,
};

#[cfg(test)]
mod tests_receipts;
#[cfg(test)]
mod tests_reconcile;
#[cfg(test)]
mod tests_shadow;
