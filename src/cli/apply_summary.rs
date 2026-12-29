//! The apply summary line and its two extra dimensions.
//!
//! Split out of `apply_output.rs` (forjar#336): adding the drift dimension put
//! that file over the repo's 500-line ceiling, which the pre-commit ratchet
//! enforces by refusing growth. The summary is the surface the whole
//! `apply-summary-distinguishability-v1` contract is about, so it is the piece
//! that earns its own module.

use super::helpers::*;
use crate::core::types;

/// Print apply summary (JSON or text).
///
/// FJ-129: `forced_noop_count` is the number of resources that --force
/// re-applied even though the lock reported them unchanged. When > 0,
/// surface a yellow note line — that's the runtime side of contract
/// `apply-summary-distinguishability-v1`, which makes claim C3
/// (idempotency) observable through --force. The contract assertion at
/// the bottom of this function rejects nonsense states (forced-noop
/// without --force, or forced-noop > converged).
/// GH-336: the clause naming how many convergences were drift REPAIRS.
///
/// Empty at zero, and that is load-bearing: the ordinary summary must stay
/// byte-identical, because other suites assert exact substrings of it
/// (`contains("0 converged")`, `contains("1 unchanged")`).
fn drift_clause(n: usize) -> String {
    if n == 0 {
        String::new()
    } else {
        format!(" ({n} repaired drift)")
    }
}

/// GH-336: name each repaired resource under the summary.
///
/// A convergence driven by observed reality is a different event from one
/// driven by a config change — the difference between a deploy and an
/// intrusion, or a deploy and a unit that keeps resetting itself. The finding
/// was already printed by the pre-apply gate, on stderr, before the run; a
/// scrollback or a CI log tail loses it by the time the summary lands.
fn print_drift_repairs(repairs: &[super::apply_drift::DriftRepair]) {
    for r in repairs {
        println!(
            "{}",
            yellow(&format!(
                "  drift-repaired: [{}] {} — {}",
                r.machine, r.resource_id, r.detail
            ))
        );
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn print_apply_summary(
    config: &types::ForjarConfig,
    results: &[types::ApplyResult],
    total_converged: u32,
    total_unchanged: u32,
    total_failed: u32,
    forced_noop_count: u32,
    drift_repaired: &[super::apply_drift::DriftRepair],
    dur_apply: std::time::Duration,
    json: bool,
) -> Result<(), String> {
    print_apply_summary_with_locks(
        config,
        results,
        total_converged,
        total_unchanged,
        total_failed,
        forced_noop_count,
        drift_repaired,
        dur_apply,
        json,
        &std::collections::BTreeMap::new(),
    )
}

#[allow(clippy::too_many_arguments)]
fn print_apply_summary_json(
    config: &types::ForjarConfig,
    results: &[types::ApplyResult],
    total_converged: u32,
    total_unchanged: u32,
    total_failed: u32,
    forced_noop_count: u32,
    actual_changes: u32,
    drift_repaired: &[super::apply_drift::DriftRepair],
    dur_apply: std::time::Duration,
    locks: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let output = serde_json::json!({
        "name": config.name,
        "machines": results,
        "locks": locks,
        "summary": {
            "total_converged": total_converged,
            "total_unchanged": total_unchanged,
            "total_failed": total_failed,
            "forced_noop_count": forced_noop_count,
            "actual_changes": actual_changes,
            "drift_repaired_count": drift_repaired.len(),
            "drift_repaired": drift_repaired
                .iter()
                .map(|d| serde_json::json!({
                    "machine": d.machine,
                    "resource": d.resource_id,
                    "detail": d.detail,
                }))
                .collect::<Vec<_>>(),
            "total_duration_seconds": dur_apply.as_secs_f64(),
        }
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&output)
            .map_err(|e| format!("JSON serialization error: {e}"))?
    );
    Ok(())
}

fn print_forced_noop_note(forced_noop_count: u32, actual_changes: u32) {
    if forced_noop_count == 0 {
        return;
    }
    println!(
        "{}",
        yellow(&format!(
            "note: --force re-ran {forced_noop_count} resource(s) the lock reported as unchanged \
             ({actual_changes} differed from the lock, {forced_noop_count} matched it). \
             This is lock-relative: run `forjar drift` for what the machines actually hold."
        ))
    );
}

#[allow(clippy::too_many_arguments)]
fn print_apply_summary_text(
    results: &[types::ApplyResult],
    total_converged: u32,
    total_unchanged: u32,
    total_failed: u32,
    forced_noop_count: u32,
    actual_changes: u32,
    drift_clause: &str,
    drift_repaired: &[super::apply_drift::DriftRepair],
    locks: &std::collections::BTreeMap<String, String>,
) {
    for result in results {
        let failed_str = if result.resources_failed > 0 {
            red(&format!("{} failed", result.resources_failed))
        } else {
            format!("{} failed", result.resources_failed)
        };
        println!(
            "{}: {} converged, {} unchanged, {} ({:.1}s)",
            bold(&result.machine),
            green(&result.resources_converged.to_string()),
            result.resources_unchanged,
            failed_str,
            result.total_duration.as_secs_f64()
        );
    }
    println!();
    if total_failed > 0 {
        println!(
            "{}",
            red(&format!(
                "Apply completed with errors: {total_converged} converged{drift_clause}, {total_unchanged} unchanged, {total_failed} FAILED"
            ))
        );
    } else {
        println!(
            "{}",
            green(&format!(
                "Apply complete: {total_converged} converged{drift_clause}, {total_unchanged} unchanged."
            ))
        );
    }
    for (m, p) in locks {
        println!("  lock ({m}): {p}");
    }
    print_drift_repairs(drift_repaired);
    print_forced_noop_note(forced_noop_count, actual_changes);
}

/// forjar#585: apply summary that names the lock each machine was written to.
#[allow(clippy::too_many_arguments)]
pub(super) fn print_apply_summary_with_locks(
    config: &types::ForjarConfig,
    results: &[types::ApplyResult],
    total_converged: u32,
    total_unchanged: u32,
    total_failed: u32,
    forced_noop_count: u32,
    drift_repaired: &[super::apply_drift::DriftRepair],
    dur_apply: std::time::Duration,
    json: bool,
    locks: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    // FJ-129 / GH-336 contracts: forced_noop and drift_repaired are subsets of total_converged.
    debug_assert!(
        forced_noop_count <= total_converged,
        "C3-FORCE-DISTINGUISHABLE violated: forced_noop ({}) > converged ({})",
        forced_noop_count,
        total_converged
    );
    debug_assert!(
        drift_repaired.len() as u32 <= total_converged,
        "drift_repaired ({}) > converged ({})",
        drift_repaired.len(),
        total_converged
    );

    let actual_changes = total_converged.saturating_sub(forced_noop_count);
    let drift_clause = drift_clause(drift_repaired.len());

    if json {
        return print_apply_summary_json(
            config,
            results,
            total_converged,
            total_unchanged,
            total_failed,
            forced_noop_count,
            actual_changes,
            drift_repaired,
            dur_apply,
            locks,
        );
    }
    print_apply_summary_text(
        results,
        total_converged,
        total_unchanged,
        total_failed,
        forced_noop_count,
        actual_changes,
        &drift_clause,
        drift_repaired,
        locks,
    );
    Ok(())
}
