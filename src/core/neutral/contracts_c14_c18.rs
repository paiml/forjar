//! FJ-SERVERLESS-001 §4 / M01–M10: provider-neutral merge-queue behaviour contract checkers
//! C-14 through C-18 and C-25 with positive and negative verification tests.

use super::mq_state_types::{validate_entry_gate, MqEntry, MqPriority};
use super::mq_throughput::BisectMode;
use crate::core::error::ForjarError;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Merge-queue behaviour contract identifiers (FJ-SERVERLESS-001 §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MqContractId {
    C14,
    C15,
    C16,
    C17,
    C18,
    C25,
}

impl MqContractId {
    /// Canonical ordered list of all merge-queue contracts.
    pub const ALL: &'static [Self] = &[
        Self::C14,
        Self::C15,
        Self::C16,
        Self::C17,
        Self::C18,
        Self::C25,
    ];

    /// Stable contract identifier string matching spec §4.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::C14 => "C-14",
            Self::C15 => "C-15",
            Self::C16 => "C-16",
            Self::C17 => "C-17",
            Self::C18 => "C-18",
            Self::C25 => "C-25",
        }
    }
}

impl fmt::Display for MqContractId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed violation returned when a merge-queue trace breaks a §4 contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MqContractViolation {
    pub id: MqContractId,
    pub detail: String,
}

impl fmt::Display for MqContractViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "contract {} violated: {}", self.id, self.detail)
    }
}

impl std::error::Error for MqContractViolation {}

impl From<MqContractViolation> for ForjarError {
    fn from(err: MqContractViolation) -> Self {
        ForjarError::validation(err.to_string())
    }
}

fn fail(id: MqContractId, detail: impl Into<String>) -> Result<(), MqContractViolation> {
    Err(MqContractViolation {
        id,
        detail: detail.into(),
    })
}

/// One base-branch fast-forward merge span checked by C-14.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeSpan {
    pub repo: String,
    pub tested_sha: String,
    pub new_base_sha: String,
    pub all_required_checks_green: bool,
}

/// One merged PR ordering record checked by C-15 (FIFO within `(repo, priority)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeOrderRecord {
    pub repo: String,
    pub pr_number: u64,
    pub priority: MqPriority,
    pub enqueued_seq: u64,
}

/// Completed bisect execution record checked by C-16.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BisectRecord {
    pub batch_prs: Vec<u64>,
    pub first_failing_pr: u64,
    pub mode: BisectMode,
    pub rounds: u32,
    pub runs: u32,
    pub ejected_culprit: Option<u64>,
    pub requeued_prs: Vec<u64>,
}

/// Terminal or active state observed for a queued PR (C-17 conservation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrOutcome {
    MergedOnce,
    Ejected { reason: String },
    StillQueued,
}

/// One merged batch build-vs-merge freshness span checked by C-18.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchFreshnessSpan {
    pub base_parent_sha: String,
    pub observed_base_at_merge: String,
    pub pr_heads: Vec<(u64, String, String)>,
}

fn is_padded(s: &str) -> bool {
    s.trim() != s
}

fn check_one_c14_span(idx: usize, s: &MergeSpan) -> Result<(), MqContractViolation> {
    if s.repo.trim().is_empty() {
        return fail(MqContractId::C14, format!("span {idx} has blank repo"));
    }
    if s.tested_sha.trim().is_empty() || s.new_base_sha.trim().is_empty() {
        return fail(
            MqContractId::C14,
            format!("span {idx} ({}) has blank SHA", s.repo),
        );
    }
    if is_padded(&s.tested_sha) || is_padded(&s.new_base_sha) {
        return fail(
            MqContractId::C14,
            format!("span {idx} ({}) has whitespace-padded SHA", s.repo),
        );
    }
    if s.tested_sha != s.new_base_sha {
        return fail(
            MqContractId::C14,
            format!(
                "span {idx} ({}) merged {} != tested {}",
                s.repo, s.new_base_sha, s.tested_sha
            ),
        );
    }
    if !s.all_required_checks_green {
        return fail(
            MqContractId::C14,
            format!("span {idx} ({}) merged without green checks", s.repo),
        );
    }
    Ok(())
}

/// C-14: every base-branch ref update is byte-identical to a green tested commit.
pub fn check_c14_tested_sha(spans: &[MergeSpan]) -> Result<(), MqContractViolation> {
    if spans.is_empty() {
        return fail(MqContractId::C14, "no merge spans recorded");
    }
    for (idx, s) in spans.iter().enumerate() {
        check_one_c14_span(idx, s)?;
    }
    Ok(())
}

/// C-15: rejects empty `records`, and verifies that within each `(repo, priority)` merged PRs
/// preserve strictly increasing `enqueued_seq`.
pub fn check_c15_fifo_within_priority(
    records: &[MergeOrderRecord],
) -> Result<(), MqContractViolation> {
    if records.is_empty() {
        return fail(MqContractId::C15, "no merge order records recorded");
    }
    let mut last_seq: BTreeMap<(&str, MqPriority), u64> = BTreeMap::new();
    for r in records {
        if r.repo.trim().is_empty() {
            return fail(
                MqContractId::C15,
                format!("PR #{} has blank repo", r.pr_number),
            );
        }
        let key = (r.repo.as_str(), r.priority);
        if let Some(&prev) = last_seq.get(&key) {
            if r.enqueued_seq <= prev {
                return fail(
                    MqContractId::C15,
                    format!(
                        "{} PR #{} ({:?}) seq {} <= prior seq {}",
                        r.repo, r.pr_number, r.priority, r.enqueued_seq, prev
                    ),
                );
            }
        }
        last_seq.insert(key, r.enqueued_seq);
    }
    Ok(())
}

fn ceil_log2(n: u32) -> u32 {
    if n <= 1 {
        0
    } else {
        u32::BITS - (n - 1).leading_zeros()
    }
}

/// C-16: red-batch bisect finishes within spec bounds on a non-empty batch with no duplicate
/// PR numbers (empty batches and duplicate PRs are rejected), ejects the first failing PR, and
/// re-queues the remaining PRs in their original order.
pub fn check_c16_bisect_isolation(rec: &BisectRecord) -> Result<(), MqContractViolation> {
    let b = rec.batch_prs.len() as u32;
    if b == 0 || !rec.batch_prs.contains(&rec.first_failing_pr) {
        return fail(
            MqContractId::C16,
            "batch_prs must be non-empty and contain first_failing_pr",
        );
    }
    let mut seen_batch = BTreeSet::new();
    for &pr in &rec.batch_prs {
        if !seen_batch.insert(pr) {
            return fail(
                MqContractId::C16,
                format!("batch_prs contains duplicate PR #{pr}"),
            );
        }
    }
    match rec.mode {
        BisectMode::Binary if rec.rounds > ceil_log2(b) => {
            return fail(
                MqContractId::C16,
                format!(
                    "binary bisect took {} rounds (> ceil(log2({b})) = {})",
                    rec.rounds,
                    ceil_log2(b)
                ),
            );
        }
        BisectMode::ParallelPrefix if rec.runs > b - 1 => {
            return fail(
                MqContractId::C16,
                format!("parallel_prefix took {} runs (> b-1 = {})", rec.runs, b - 1),
            );
        }
        _ => {}
    }
    if rec.ejected_culprit != Some(rec.first_failing_pr) {
        return fail(
            MqContractId::C16,
            format!(
                "ejected {:?}, expected first failing PR #{}",
                rec.ejected_culprit, rec.first_failing_pr
            ),
        );
    }
    let expected_requeued: Vec<u64> = rec
        .batch_prs
        .iter()
        .copied()
        .filter(|&p| p != rec.first_failing_pr)
        .collect();
    if rec.requeued_prs != expected_requeued {
        return fail(
            MqContractId::C16,
            format!(
                "requeued {:?} != expected {:?}",
                rec.requeued_prs, expected_requeued
            ),
        );
    }
    Ok(())
}

/// C-17: 1-to-1 conservation between `queued_prs` (no duplicate queued entries) and `outcomes`
/// (exactly one outcome per queued PR, non-blank ejection reasons, no dropped or extra PRs).
pub fn check_c17_conservation(
    queued_prs: &[u64],
    outcomes: &[(u64, PrOutcome)],
) -> Result<(), MqContractViolation> {
    let mut expected = BTreeSet::new();
    for &pr in queued_prs {
        if !expected.insert(pr) {
            return fail(MqContractId::C17, format!("PR #{pr} queued more than once"));
        }
    }
    let mut seen = BTreeSet::new();
    for (pr, outcome) in outcomes {
        if !seen.insert(*pr) {
            return fail(
                MqContractId::C17,
                format!("PR #{pr} has duplicate outcome span"),
            );
        }
        if matches!(outcome, PrOutcome::Ejected { reason } if reason.trim().is_empty()) {
            return fail(
                MqContractId::C17,
                format!("PR #{pr} ejected without reason"),
            );
        }
    }
    if seen != expected {
        return fail(
            MqContractId::C17,
            format!("outcome PR set {seen:?} != queued PR set {expected:?}"),
        );
    }
    Ok(())
}

fn check_batch_pr_heads(
    idx: usize,
    pr_heads: &[(u64, String, String)],
) -> Result<(), MqContractViolation> {
    let mut seen_prs = BTreeSet::new();
    for (pr, built, observed) in pr_heads {
        if !seen_prs.insert(*pr) {
            return fail(
                MqContractId::C18,
                format!("batch {idx} contains duplicate PR #{pr}"),
            );
        }
        if built.trim().is_empty() {
            return fail(
                MqContractId::C18,
                format!("batch {idx} PR #{pr} has blank built head"),
            );
        }
        if is_padded(built) || is_padded(observed) {
            return fail(
                MqContractId::C18,
                format!("batch {idx} PR #{pr} has whitespace-padded head SHA"),
            );
        }
        if built != observed {
            return fail(
                MqContractId::C18,
                format!("batch {idx} PR #{pr} built '{built}' != observed '{observed}'"),
            );
        }
    }
    Ok(())
}

fn check_single_batch_freshness(
    idx: usize,
    s: &BatchFreshnessSpan,
) -> Result<(), MqContractViolation> {
    if s.base_parent_sha.trim().is_empty() {
        return fail(
            MqContractId::C18,
            format!("batch {idx} has blank base_parent_sha"),
        );
    }
    if is_padded(&s.base_parent_sha) || is_padded(&s.observed_base_at_merge) {
        return fail(
            MqContractId::C18,
            format!("batch {idx} has whitespace-padded base SHA"),
        );
    }
    if s.base_parent_sha != s.observed_base_at_merge {
        return fail(
            MqContractId::C18,
            format!(
                "batch {idx} base parent '{}' != observed '{}'",
                s.base_parent_sha, s.observed_base_at_merge
            ),
        );
    }
    if s.pr_heads.is_empty() {
        return fail(MqContractId::C18, format!("batch {idx} has no member PRs"));
    }
    check_batch_pr_heads(idx, &s.pr_heads)
}

/// C-18: rejects empty traces, batches with no member PRs, and blank or mismatched base-parent
/// or member PR head SHAs against the caller-supplied observed SHAs in each
/// [`BatchFreshnessSpan`].
pub fn check_c18_head_freshness(spans: &[BatchFreshnessSpan]) -> Result<(), MqContractViolation> {
    if spans.is_empty() {
        return fail(MqContractId::C18, "no batch freshness spans recorded");
    }
    for (idx, s) in spans.iter().enumerate() {
        check_single_batch_freshness(idx, s)?;
    }
    Ok(())
}

/// C-25: rejects empty `entries`, and verifies that every entry passes
/// [`crate::core::neutral::mq_state_types::validate_entry_gate`] (N23/C-25 receipt +
/// `Pmat-Ticket` gate).
pub fn check_c25_entry_gate(entries: &[MqEntry]) -> Result<(), MqContractViolation> {
    if entries.is_empty() {
        return fail(MqContractId::C25, "no admitted entries recorded");
    }
    for entry in entries {
        if let Err(err) = validate_entry_gate(entry) {
            return fail(MqContractId::C25, err.to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "contracts_c14_c18_tests.rs"]
mod tests;
