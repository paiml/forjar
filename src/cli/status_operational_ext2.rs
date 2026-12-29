//! Phase 100 — Fleet Apply Cadence, Error Classification, Convergence Summary.

use std::path::Path;

use super::helpers::discover_machines;
use crate::core::{state, types};

// ── Helpers ─────────────────────────────────────────────────────────────────

// RFC-3339 parser: the one copy lives in `status_fleet_insight`.
use super::status_fleet_insight::age_secs;
#[cfg(test)]
pub(super) use super::status_fleet_insight::parse_rfc3339_to_epoch;

/// Return current Unix epoch in seconds.
pub(super) fn now_epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Filter machines by optional name.
pub(super) fn filtered_machines(state_dir: &Path, machine: Option<&str>) -> Vec<String> {
    let all = discover_machines(state_dir);
    match machine {
        Some(m) => all.into_iter().filter(|n| n == m).collect(),
        None => all,
    }
}

/// Classify resources in a lock file into (converged, drifted, failed, unknown).
pub(super) fn classify_resources(lock: &types::StateLock) -> (usize, usize, usize, usize) {
    let mut converged = 0usize;
    let mut drifted = 0usize;
    let mut failed = 0usize;
    let mut unknown = 0usize;
    for rl in lock.resources.values() {
        match rl.status {
            types::ResourceStatus::Converged => converged += 1,
            types::ResourceStatus::Drifted => drifted += 1,
            types::ResourceStatus::Failed => failed += 1,
            types::ResourceStatus::Unknown => unknown += 1,
        }
    }
    (converged, drifted, failed, unknown)
}

// ── FJ-1061: Fleet Apply Cadence ────────────────────────────────────────────

/// FJ-1061: `status --fleet-apply-cadence`
///
/// Reports the age of each machine's lock file based on `generated_at`.
pub(crate) fn cmd_status_fleet_apply_cadence(
    state_dir: &Path,
    machine: Option<&str>,
    json: bool,
) -> Result<(), String> {
    let machines = filtered_machines(state_dir, machine);
    let now = now_epoch();
    let mut rows: Vec<(String, String, Option<u64>)> = Vec::new();
    for m in &machines {
        if let Ok(Some(lock)) = state::load_lock(state_dir, m) {
            let age_hours = age_secs(&lock.generated_at, now).map(|secs| secs / 3600);
            rows.push((m.clone(), lock.generated_at.clone(), age_hours));
        }
    }
    print_fleet_apply_cadence(&rows, json);
    Ok(())
}

fn print_fleet_apply_cadence(rows: &[(String, String, Option<u64>)], json: bool) {
    if json {
        let entries: Vec<serde_json::Value> = rows.iter().map(|(m, ts, age)| {
            serde_json::json!({"machine": m, "last_apply": ts, "age_hours": age})
        }).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({"fleet_apply_cadence":{"machines": entries}})
            )
            .unwrap_or_default()
        );
    } else {
        println!("=== Fleet Apply Cadence ===");
        if rows.is_empty() {
            println!("  No machine state found.");
        }
        for (m, _ts, age) in rows {
            match age {
                Some(hours) => println!("  {m}: last apply {hours}h ago"),
                None => println!("  {m}: last apply unknown"),
            }
        }
    }
}

// ── FJ-1064: Machine Resource Error Classification ──────────────────────────

/// FJ-1064: `status --machine-resource-error-classification`
///
/// For each machine, classify resources by status: converged, drifted, failed, unknown.
pub(crate) fn cmd_status_machine_resource_error_classification(
    state_dir: &Path,
    machine: Option<&str>,
    json: bool,
) -> Result<(), String> {
    let machines = filtered_machines(state_dir, machine);
    let mut rows: Vec<(String, usize, usize, usize, usize)> = Vec::new();
    for m in &machines {
        if let Ok(Some(lock)) = state::load_lock(state_dir, m) {
            let (c, d, f, u) = classify_resources(&lock);
            rows.push((m.clone(), c, d, f, u));
        }
    }
    if json {
        let entries: Vec<serde_json::Value> = rows.iter().map(|(m, c, d, f, u)| {
            serde_json::json!({"machine": m, "converged": c, "drifted": d, "failed": f, "unknown": u})
        }).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({"error_classification":{"machines": entries}})
            )
            .unwrap_or_default()
        );
    } else {
        println!("=== Resource Error Classification ===");
        if rows.is_empty() {
            println!("  No machine state found.");
        }
        for (m, c, d, f, u) in &rows {
            println!("  {m}: converged={c}, drifted={d}, failed={f}, unknown={u}");
        }
    }
    Ok(())
}

// ── FJ-1067: Fleet Resource Convergence Summary ─────────────────────────────

/// FJ-1067: `status --fleet-resource-convergence-summary`
///
/// Compute overall fleet convergence: total resources, converged count, percentage.
pub(crate) fn cmd_status_fleet_resource_convergence_summary(
    state_dir: &Path,
    machine: Option<&str>,
    json: bool,
) -> Result<(), String> {
    let machines = filtered_machines(state_dir, machine);
    let mut total = 0usize;
    let mut converged = 0usize;
    for m in &machines {
        if let Ok(Some(lock)) = state::load_lock(state_dir, m) {
            let (c, _d, _f, _u) = classify_resources(&lock);
            total += lock.resources.len();
            converged += c;
        }
    }
    let pct = if total > 0 {
        converged as f64 / total as f64 * 100.0
    } else {
        0.0
    };
    if json {
        println!("{}", serde_json::to_string_pretty(
            &serde_json::json!({"convergence_summary":{"total": total, "converged": converged, "percentage": (pct * 10.0).round() / 10.0}})
        ).unwrap_or_default());
    } else {
        println!("=== Fleet Convergence Summary ===");
        println!("  Total: {total}, Converged: {converged}, Convergence: {pct:.1}%");
    }
    Ok(())
}
