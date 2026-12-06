//! Pure receipt parser and evaluator for merge-queue review verdicts.

use super::types::{BotComment, ParsedReceipt, PrSnapshot, QueuePolicy, ReceiptEvaluation};

/// True if `sha` is an exact 40-character ASCII hexadecimal commit hash.
pub fn is_valid_sha40(_sha: &str) -> bool {
    unimplemented!("red-phase stub")
}

/// True if `lane` identifies a Neon review lane (`neon` or `neon-*`).
pub fn is_neon_lane(_lane: &str) -> bool {
    unimplemented!("red-phase stub")
}

/// True if `comment` comes from a pinned trusted bot in `policy`.
pub fn is_trusted_poster(_policy: &QueuePolicy, _comment: &BotComment) -> bool {
    unimplemented!("red-phase stub")
}

/// Parse a single trusted receipt matching `expected_head_sha`.
pub fn parse_receipt(_comment: &BotComment, _expected_head_sha: &str) -> Option<ParsedReceipt> {
    unimplemented!("red-phase stub")
}

/// Evaluate all trusted review receipts on `pr` at `pr.head_sha`.
pub fn evaluate_receipts(_policy: &QueuePolicy, _pr: &PrSnapshot) -> ReceiptEvaluation {
    unimplemented!("red-phase stub")
}
