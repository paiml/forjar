//! FJ-SERVERLESS-001 M10: composite merge-queue gate evaluator composing M01 manifest
//! validation (`mq_manifest`), §4 behaviour contract checkers (`contracts_c14_c18`), and
//! staged rollout gating (`mq_rollout_gate`).
//!
//! Operates strictly in-process over caller-supplied YAML, contract trace slices, and a
//! [`RolloutObservation`]; it performs no network or filesystem I/O.

use super::contracts_c14_c18::{
    check_c14_tested_sha, check_c15_fifo_within_priority, check_c16_bisect_isolation,
    check_c17_conservation, check_c18_head_freshness, check_c25_entry_gate, BatchFreshnessSpan,
    BisectRecord, MergeOrderRecord, MergeSpan, MqContractId, MqContractViolation, PrOutcome,
};
use super::mq_manifest::{parse_and_validate_mq_manifest, MqManifestError};
use super::mq_rollout_gate::{evaluate_rollout_gate, RolloutDecision, RolloutObservation};
use super::mq_state_types::MqEntry;

/// Complete in-process evidence bundle evaluated by [`evaluate_mq_gate_bundle`].
///
/// Anti-vacuity: `merge_spans`, `merge_order`, `queued_prs`, `freshness_spans`, and
/// `admitted_entries` must each be non-empty. `bisect_records` may be empty when no red
/// batches occurred during the rollout window; every supplied record is checked against C-16.
#[derive(Debug, Clone)]
pub struct MqEvidenceBundle<'a> {
    pub manifest_yaml: &'a str,
    pub allowed_hotfix_actors: &'a [&'a str],
    pub merge_spans: &'a [MergeSpan],
    pub merge_order: &'a [MergeOrderRecord],
    pub bisect_records: &'a [BisectRecord],
    pub queued_prs: &'a [u64],
    pub pr_outcomes: &'a [(u64, PrOutcome)],
    pub freshness_spans: &'a [BatchFreshnessSpan],
    pub admitted_entries: &'a [MqEntry],
    pub rollout: RolloutObservation,
    pub min_throughput_ratio: f64,
}

/// Composite verdict returned by [`evaluate_mq_gate_bundle`].
#[derive(Debug, Clone, PartialEq)]
pub struct MqGateBundleVerdict {
    pub manifest_error: Option<MqManifestError>,
    pub contract_violations: Vec<MqContractViolation>,
    pub rollout_decision: RolloutDecision,
}

impl MqGateBundleVerdict {
    /// True only when the manifest validated cleanly, zero contract violations were found,
    /// and the staged rollout decision is `Advance` or `Complete`.
    pub fn is_passing(&self) -> bool {
        self.manifest_error.is_none()
            && self.contract_violations.is_empty()
            && matches!(
                self.rollout_decision,
                RolloutDecision::Advance { .. } | RolloutDecision::Complete { .. }
            )
    }
}

fn push_if_err(out: &mut Vec<MqContractViolation>, res: Result<(), MqContractViolation>) {
    if let Err(v) = res {
        out.push(v);
    }
}

fn collect_contract_violations(bundle: &MqEvidenceBundle<'_>) -> Vec<MqContractViolation> {
    let mut violations = Vec::new();
    if bundle.merge_spans.is_empty() {
        violations.push(MqContractViolation {
            id: MqContractId::C14,
            detail: "no merge spans recorded".into(),
        });
    } else {
        push_if_err(&mut violations, check_c14_tested_sha(bundle.merge_spans));
    }
    if bundle.merge_order.is_empty() {
        violations.push(MqContractViolation {
            id: MqContractId::C15,
            detail: "no merge order records recorded".into(),
        });
    } else {
        push_if_err(
            &mut violations,
            check_c15_fifo_within_priority(bundle.merge_order),
        );
    }
    for rec in bundle.bisect_records {
        push_if_err(&mut violations, check_c16_bisect_isolation(rec));
    }
    if bundle.queued_prs.is_empty() {
        violations.push(MqContractViolation {
            id: MqContractId::C17,
            detail: "no queued PRs recorded".into(),
        });
    } else {
        push_if_err(
            &mut violations,
            check_c17_conservation(bundle.queued_prs, bundle.pr_outcomes),
        );
    }
    if bundle.freshness_spans.is_empty() {
        violations.push(MqContractViolation {
            id: MqContractId::C18,
            detail: "no batch freshness spans recorded".into(),
        });
    } else {
        push_if_err(
            &mut violations,
            check_c18_head_freshness(bundle.freshness_spans),
        );
    }
    if bundle.admitted_entries.is_empty() {
        violations.push(MqContractViolation {
            id: MqContractId::C25,
            detail: "no admitted entries recorded".into(),
        });
    } else {
        push_if_err(
            &mut violations,
            check_c25_entry_gate(bundle.admitted_entries),
        );
    }
    violations
}

fn build_halt_reasons(
    manifest_error: Option<&MqManifestError>,
    violations: &[MqContractViolation],
    base_decision: RolloutDecision,
) -> RolloutDecision {
    let mut reasons = Vec::new();
    if let Some(err) = manifest_error {
        reasons.push(format!("manifest: {err}"));
    }
    for v in violations {
        reasons.push(v.to_string());
    }
    if let RolloutDecision::Halt { reasons: base } = base_decision {
        reasons.extend(base);
    }
    RolloutDecision::Halt { reasons }
}

/// Evaluate manifest validity, all §4 contracts (C-14..C-18 and C-25), and staged rollout
/// criteria in one non-short-circuiting pass.
///
/// Any manifest error or contract violation forces [`RolloutDecision::Halt`] (combining any
/// raw `Halt` reasons from [`evaluate_rollout_gate`]) regardless of the raw `c14_violations`
/// or `c17_violations` counters in `bundle.rollout`.
pub fn evaluate_mq_gate_bundle(bundle: &MqEvidenceBundle<'_>) -> MqGateBundleVerdict {
    let manifest_error =
        parse_and_validate_mq_manifest(bundle.manifest_yaml, bundle.allowed_hotfix_actors).err();
    let contract_violations = collect_contract_violations(bundle);
    let base_decision = evaluate_rollout_gate(&bundle.rollout, bundle.min_throughput_ratio);
    let rollout_decision = if manifest_error.is_some() || !contract_violations.is_empty() {
        build_halt_reasons(manifest_error.as_ref(), &contract_violations, base_decision)
    } else {
        base_decision
    };

    MqGateBundleVerdict {
        manifest_error,
        contract_violations,
        rollout_decision,
    }
}

#[cfg(test)]
#[path = "mq_gate_bundle_tests.rs"]
mod tests;
