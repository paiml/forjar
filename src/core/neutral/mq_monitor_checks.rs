//! Stateless span checks for C-14, C-16 and C-18. Each fails closed: a blank or
//! whitespace-padded SHA or a missing piece of evidence is a violation, never a pass.

use super::{violation, FlakeConfirmation, MqViolation, PrefixVerdict};
use std::collections::BTreeSet;

fn is_invalid_sha(sha: &str) -> bool {
    sha.trim().is_empty() || sha.trim() != sha
}

pub(super) fn check_c14(
    repo: &str,
    pr_number: u64,
    tested_sha: &str,
    pushed_sha: &str,
) -> Option<MqViolation> {
    if is_invalid_sha(tested_sha) || tested_sha != pushed_sha {
        return Some(violation(
            "C-14",
            repo,
            format!("PR #{pr_number} pushed SHA '{pushed_sha}' != tested '{tested_sha}'"),
        ));
    }
    None
}

pub(super) fn check_c18(
    repo: &str,
    pr_number: u64,
    tested_head_sha: &str,
    live_head_sha: &str,
) -> Option<MqViolation> {
    if is_invalid_sha(tested_head_sha) || tested_head_sha != live_head_sha {
        return Some(violation(
            "C-18",
            repo,
            format!(
                "PR #{pr_number} head moved: tested '{tested_head_sha}' != live '{live_head_sha}'"
            ),
        ));
    }
    None
}

/// True only for a `Green` re-run of exactly `batch_sha`, the commit that went red.
fn confirms_flake_of(flake: &FlakeConfirmation, batch_sha: &str) -> bool {
    flake.red_batch_sha == batch_sha
        && flake.rerun_sha == batch_sha
        && flake.rerun_verdict == PrefixVerdict::Green
}

/// C-16 shape check; returns the violation detail, if any. Reuse of a confirmation is
/// checked by the monitor, which holds the spent set.
pub(super) fn check_c16(
    batch_sha: &str,
    batch_prs: &[u64],
    ejected_pr: Option<u64>,
    requeued_prs: &[u64],
    flake: Option<&FlakeConfirmation>,
) -> Option<String> {
    if batch_sha.trim().is_empty() {
        return Some(format!("bisect of {batch_prs:?} names no red batch commit"));
    }
    if batch_sha.trim() != batch_sha {
        return Some(format!(
            "bisect of {batch_prs:?} names whitespace-padded red batch commit '{batch_sha}'"
        ));
    }
    if batch_prs.is_empty() {
        return Some("bisect completed on empty batch".into());
    }
    let unique: BTreeSet<u64> = batch_prs.iter().copied().collect();
    if unique.len() != batch_prs.len() {
        return Some(format!(
            "bisect batch contains duplicate PRs: {batch_prs:?}"
        ));
    }
    let flake_confirmed = flake.is_some_and(|f| confirms_flake_of(f, batch_sha));
    let expected_requeue: Vec<u64> = match ejected_pr {
        Some(culprit) if !unique.contains(&culprit) => {
            return Some(format!(
                "bisect ejected PR #{culprit} not in batch {batch_prs:?}"
            ));
        }
        Some(culprit) if flake_confirmed => {
            return Some(format!(
                "bisect ejected PR #{culprit} although batch '{batch_sha}' re-ran green (flake)"
            ));
        }
        Some(culprit) => batch_prs
            .iter()
            .copied()
            .filter(|&p| p != culprit)
            .collect(),
        None if !flake_confirmed => {
            return Some(format!(
                "bisect ejected no PR from {batch_prs:?} without a green re-run of the red \
                 batch commit '{batch_sha}': {flake:?}"
            ));
        }
        None => batch_prs.to_vec(),
    };
    if requeued_prs != expected_requeue.as_slice() {
        return Some(format!(
            "bisect requeue {requeued_prs:?} != expected FIFO {expected_requeue:?}"
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c14_blank_tested_sha_is_a_violation_even_when_it_matches_pushed() {
        assert!(check_c14("repo", 1, "", "").is_some());
        assert!(check_c14("repo", 1, "   ", "   ").is_some());
    }

    #[test]
    fn c14_padded_tested_sha_is_a_violation_even_when_it_matches_pushed() {
        assert!(check_c14("repo", 1, " abc", " abc").is_some());
        assert!(check_c14("repo", 1, "abc ", "abc ").is_some());
    }

    #[test]
    fn c14_clean_matching_sha_passes_for_two_different_inputs() {
        assert!(check_c14("repo", 1, "abc111", "abc111").is_none());
        assert!(check_c14("repo", 9, "0123456789abcdef", "0123456789abcdef").is_none());
    }

    #[test]
    fn c14_boundary_one_character_is_valid_and_one_space_is_blank() {
        assert!(check_c14("repo", 1, "a", "a").is_none());
        assert!(check_c14("repo", 1, " ", " ").is_some());
    }

    #[test]
    fn c18_blank_or_padded_tested_head_is_a_violation_even_when_live_matches() {
        assert!(check_c18("repo", 2, "  ", "  ").is_some());
        assert!(check_c18("repo", 2, " deadbeef", " deadbeef").is_some());
        assert!(check_c18("repo", 2, "deadbeef", "deadbeef").is_none());
        assert!(check_c18("repo", 2, "cafe0001", "cafe0001").is_none());
    }
}
