//! Pure receipt parser and evaluator for merge-queue review verdicts.
//!
//! Implements FS-0451 / DEVOPS-001 receipt rules with zero I/O:
//! - Only pinned trusted bots (`is_bot == true`, matching `login` AND `id`) are trusted.
//! - `LANE:`, `HEAD:`, `VERDICT:` are parsed from the top 8 non-empty lines.
//! - `HEAD:` must match `pr.head_sha` as an exact 40-hex commit hash.
//! - Full-body scan for `VERDICT: FAIL` overrides any header verdict (veto).
//! - One active verdict per `(lane, head_sha)` (latest timestamp wins; ties fail closed).
//! - A `FAIL` from lane X is cleared only by a later `PASS` from lane X at the same head
//!   or by a new commit advancing `pr.head_sha`.

use super::types::{
    BotComment, ParsedReceipt, PrSnapshot, QueuePolicy, ReceiptEvaluation, Verdict,
};
use std::collections::{BTreeMap, BTreeSet};

const HEADER_SCAN_LINES: usize = 8;

/// True if `sha` is an exact 40-character ASCII hexadecimal commit hash.
pub fn is_valid_sha40(sha: &str) -> bool {
    sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

/// True if `lane` identifies a Neon review lane (`neon` or `neon-*`).
pub fn is_neon_lane(lane: &str) -> bool {
    let lower = lane.trim().to_ascii_lowercase();
    lower == "neon" || lower.starts_with("neon-")
}

/// True if `comment` comes from a pinned trusted bot in `policy`.
pub fn is_trusted_poster(policy: &QueuePolicy, comment: &BotComment) -> bool {
    if !comment.is_bot {
        return false;
    }
    policy
        .trusted_posters
        .iter()
        .any(|p| p.is_bot && p.login == comment.author_login && p.id == comment.author_id)
}

const VERDICT_PUNCT: &[char] = &[':', '.', ',', ';', '!', '(', ')', '[', ']', '*', '`'];

fn parse_verdict_token(raw: &str) -> Option<Verdict> {
    let token = raw.split_whitespace().next()?.trim_matches(VERDICT_PUNCT);
    match token {
        "PASS" => Some(Verdict::Pass),
        "FAIL" => Some(Verdict::Fail),
        _ => None,
    }
}

fn body_has_fail_veto(body: &str) -> bool {
    body.lines()
        .map(str::trim)
        .filter_map(|line| line.strip_prefix("VERDICT:"))
        .any(|val| parse_verdict_token(val) == Some(Verdict::Fail))
}

#[derive(Default)]
struct HeaderFields<'a> {
    lane: Option<&'a str>,
    head: Option<&'a str>,
    verdict: Option<Verdict>,
}

fn parse_header_fields(body: &str) -> HeaderFields<'_> {
    let mut fields = HeaderFields::default();
    for line in body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(HEADER_SCAN_LINES)
    {
        if let Some(val) = line.strip_prefix("LANE:") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                fields.lane = Some(trimmed);
            }
        } else if let Some(val) = line.strip_prefix("HEAD:") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                fields.head = Some(trimmed);
            }
        } else if let Some(val) = line.strip_prefix("VERDICT:") {
            fields.verdict = parse_verdict_token(val);
        }
    }
    fields
}

/// Parse a single receipt matching `expected_head_sha` (exact 40-hex match).
pub fn parse_receipt(comment: &BotComment, expected_head_sha: &str) -> Option<ParsedReceipt> {
    if !is_valid_sha40(expected_head_sha) {
        return None;
    }
    let header = parse_header_fields(&comment.body);
    let head = header.head?;
    if !is_valid_sha40(head) || !head.eq_ignore_ascii_case(expected_head_sha) {
        return None;
    }
    let veto_fail = body_has_fail_veto(&comment.body);
    let verdict = if veto_fail {
        Verdict::Fail
    } else {
        header.verdict?
    };
    let lane = match header.lane {
        Some(l) => l.to_ascii_lowercase(),
        None if veto_fail => "_unattributed".to_string(),
        None => return None,
    };
    Some(ParsedReceipt {
        lane,
        head_sha: head.to_ascii_lowercase(),
        verdict,
        created_at_epoch: comment.created_at_epoch,
    })
}

fn collect_active_verdicts(policy: &QueuePolicy, pr: &PrSnapshot) -> BTreeMap<String, Verdict> {
    let mut latest: BTreeMap<String, (u64, Verdict)> = BTreeMap::new();
    for comment in &pr.comments {
        if !is_trusted_poster(policy, comment) {
            continue;
        }
        let Some(receipt) = parse_receipt(comment, &pr.head_sha) else {
            continue;
        };
        match latest.get(&receipt.lane).copied() {
            Some((cur_ts, _)) if receipt.created_at_epoch < cur_ts => {}
            Some((cur_ts, Verdict::Fail))
                if receipt.created_at_epoch == cur_ts && receipt.verdict == Verdict::Pass => {}
            _ => {
                latest.insert(receipt.lane, (receipt.created_at_epoch, receipt.verdict));
            }
        }
    }
    latest
        .into_iter()
        .map(|(lane, (_, verdict))| (lane, verdict))
        .collect()
}

fn verdict_failure_reason(
    policy: &QueuePolicy,
    pr: &PrSnapshot,
    uncleared_fails: &[String],
    non_author_passes: &[String],
    neon_passes: &[String],
) -> Option<String> {
    if !uncleared_fails.is_empty() {
        return Some("uncleared_fail".to_string());
    }
    if non_author_passes.is_empty() {
        return Some("missing_non_author_pass".to_string());
    }
    if pr.gate_path && policy.require_neon_on_gate_path {
        if neon_passes.is_empty() {
            return Some("missing_neon_pass".to_string());
        }
        if non_author_passes.len() < 2 {
            return Some("missing_distinct_non_author_pass".to_string());
        }
    }
    None
}

/// Evaluate all trusted review receipts on `pr` at `pr.head_sha`.
pub fn evaluate_receipts(policy: &QueuePolicy, pr: &PrSnapshot) -> ReceiptEvaluation {
    if !is_valid_sha40(&pr.head_sha) {
        return ReceiptEvaluation {
            valid: false,
            active_verdicts: BTreeMap::new(),
            non_author_passes: Vec::new(),
            neon_passes: Vec::new(),
            uncleared_fails: Vec::new(),
            reason: Some("invalid_head_sha".to_string()),
        };
    }
    let active_verdicts = collect_active_verdicts(policy, pr);
    let authoring: BTreeSet<String> = pr
        .authoring_lanes
        .iter()
        .map(|l| l.trim().to_ascii_lowercase())
        .collect();

    let mut uncleared_fails = Vec::new();
    let mut non_author_passes = Vec::new();
    let mut neon_passes = Vec::new();
    for (lane, verdict) in &active_verdicts {
        match verdict {
            Verdict::Fail => uncleared_fails.push(lane.clone()),
            Verdict::Pass if !authoring.contains(lane) => {
                if is_neon_lane(lane) {
                    neon_passes.push(lane.clone());
                }
                non_author_passes.push(lane.clone());
            }
            Verdict::Pass => {}
        }
    }
    let reason = verdict_failure_reason(
        policy,
        pr,
        &uncleared_fails,
        &non_author_passes,
        &neon_passes,
    );
    ReceiptEvaluation {
        valid: reason.is_none(),
        active_verdicts,
        non_author_passes,
        neon_passes,
        uncleared_fails,
        reason,
    }
}
