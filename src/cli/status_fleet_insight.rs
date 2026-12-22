//! Phase 101 — Fleet Insight & Dependency Quality: status commands (FJ-1069, FJ-1072, FJ-1075).

use std::path::Path;

use super::helpers::discover_machines;
use crate::core::{state, types};

// ── Helpers ─────────────────────────────────────────────────────────────────

/// Minimal RFC-3339 timestamp parser returning seconds since Unix epoch.
///
/// Returns `None` unless every field is in range: month 1..=12, day 1..=the
/// length of that month (leap years included), hour 0..=23, minute 0..=59 and
/// second 0..=60 (a leap second is accepted). Years are 4 digits, so the year
/// loop is bounded by 9999.
pub(super) fn parse_rfc3339_to_epoch(s: &str) -> Option<u64> {
    if s.len() < 19 {
        return None;
    }
    let year: u64 = s.get(0..4)?.parse().ok()?;
    let month: u64 = s.get(5..7)?.parse().ok()?;
    let day: u64 = s.get(8..10)?.parse().ok()?;
    let hour: u64 = s.get(11..13)?.parse().ok()?;
    let min: u64 = s.get(14..16)?.parse().ok()?;
    let sec: u64 = s.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=days_in_month(year, month)).contains(&day)
        || hour > 23
        || min > 59
        || sec > 60
    {
        return None;
    }
    let mut days: u64 = 0;
    for y in 1970..year {
        days += if is_leap(y) { 366 } else { 365 };
    }
    for m in 1..month {
        days += days_in_month(year, m);
    }
    days += day - 1;
    Some(days * 86_400 + hour * 3600 + min * 60 + sec)
}

/// Number of days in `month` (1..=12) of `year`.
fn days_in_month(year: u64, month: u64) -> u64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn is_leap(y: u64) -> bool {
    (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400)
}

/// Return current Unix epoch in seconds.
pub(super) fn now_epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Seconds from `timestamp` to `now`: 0 for a time in the future, `None` when
/// the timestamp cannot be read, so a bad date is never shown as a fresh one.
pub(super) fn age_secs(timestamp: &str, now: u64) -> Option<u64> {
    parse_rfc3339_to_epoch(timestamp).map(|epoch| now.saturating_sub(epoch))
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

/// Default staleness threshold in seconds (7 days).
const STALENESS_THRESHOLD_SECS: u64 = 7 * 24 * 3600;

// ── FJ-1069: Fleet Resource Staleness Report ────────────────────────────────

/// Compute staleness for a single machine lock file. An unknown age counts as stale.
pub(super) fn staleness_row(
    state_dir: &Path,
    m: &str,
    now: u64,
) -> Option<(String, String, Option<u64>, bool)> {
    let lock = state::load_lock(state_dir, m).ok()??;
    let age = age_secs(&lock.generated_at, now);
    let stale = age.is_none_or(|secs| secs >= STALENESS_THRESHOLD_SECS);
    Some((m.to_string(), lock.generated_at.clone(), age, stale))
}

/// FJ-1069: `status --fleet-resource-staleness-report`
pub(crate) fn cmd_status_fleet_resource_staleness_report(
    state_dir: &Path,
    machine: Option<&str>,
    json: bool,
) -> Result<(), String> {
    let machines = filtered_machines(state_dir, machine);
    let now = now_epoch();
    let rows: Vec<_> = machines
        .iter()
        .filter_map(|m| staleness_row(state_dir, m, now))
        .collect();
    if json {
        let entries: Vec<serde_json::Value> = rows.iter().map(|(m, ts, age, stale)| {
            serde_json::json!({"machine": m, "generated_at": ts, "age_days": age.map(|secs| secs / 86_400), "stale": *stale})
        }).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({"staleness_report": entries}))
                .unwrap_or_default()
        );
    } else {
        println!("=== Fleet Resource Staleness Report ===");
        if rows.is_empty() {
            println!("  No machine state found.");
        }
        for (m, _ts, age, stale) in &rows {
            let label = if *stale { " [STALE]" } else { "" };
            match age {
                Some(secs) => println!("  {m}: {}d old{label}", secs / 86_400),
                None => println!("  {m}: age unknown{label}"),
            }
        }
    }
    Ok(())
}

// ── FJ-1072: Machine Resource Type Distribution ─────────────────────────────

/// FJ-1072: `status --machine-resource-type-distribution`
///
/// Shows per-machine breakdown of resource types (file, package, service, etc.).
/// Parses lock files, counts resources by type per machine, and prints a table.
pub(crate) fn cmd_status_machine_resource_type_distribution(
    state_dir: &Path,
    machine: Option<&str>,
    json: bool,
) -> Result<(), String> {
    let machines = filtered_machines(state_dir, machine);
    let mut rows: Vec<(String, std::collections::BTreeMap<String, usize>)> = Vec::new();
    for m in &machines {
        if let Ok(Some(lock)) = state::load_lock(state_dir, m) {
            let mut counts: std::collections::BTreeMap<String, usize> =
                std::collections::BTreeMap::new();
            for rl in lock.resources.values() {
                *counts.entry(rl.resource_type.to_string()).or_insert(0) += 1;
            }
            rows.push((m.clone(), counts));
        }
    }
    if json {
        let entries: Vec<serde_json::Value> = rows
            .iter()
            .map(|(m, counts)| serde_json::json!({"machine": m, "types": counts}))
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({"type_distribution": entries}))
                .unwrap_or_default()
        );
    } else {
        println!("=== Machine Resource Type Distribution ===");
        if rows.is_empty() {
            println!("  No machine state found.");
        }
        for (m, counts) in &rows {
            let parts: Vec<String> = counts.iter().map(|(t, c)| format!("{t}={c}")).collect();
            println!("  {}: {}", m, parts.join(", "));
        }
    }
    Ok(())
}

// ── FJ-1075: Fleet Machine Health Score ─────────────────────────────────────

/// FJ-1075: `status --fleet-machine-health-score`
///
/// Computes a composite health score per machine based on convergence, drift,
/// and error rates. Score = converged_pct * 100, penalized by drift and failures.
pub(crate) fn cmd_status_fleet_machine_health_score(
    state_dir: &Path,
    machine: Option<&str>,
    json: bool,
) -> Result<(), String> {
    let machines = filtered_machines(state_dir, machine);
    let mut rows: Vec<(String, f64, f64, f64, f64)> = Vec::new();
    for m in &machines {
        if let Ok(Some(lock)) = state::load_lock(state_dir, m) {
            let (c, d, f, u) = classify_resources(&lock);
            let total = c + d + f + u;
            if total == 0 {
                rows.push((m.clone(), 0.0, 0.0, 0.0, 0.0));
                continue;
            }
            let converged_pct = c as f64 / total as f64;
            let drifted_pct = d as f64 / total as f64;
            let failed_pct = f as f64 / total as f64;
            // Score: base from converged percentage, penalized by drift and failures
            let score = (converged_pct * 100.0) - (drifted_pct * 25.0) - (failed_pct * 50.0);
            let score = score.clamp(0.0, 100.0);
            rows.push((
                m.clone(),
                score,
                converged_pct * 100.0,
                drifted_pct * 100.0,
                failed_pct * 100.0,
            ));
        }
    }
    if json {
        let entries: Vec<serde_json::Value> = rows
            .iter()
            .map(|(m, score, conv, drift, fail)| {
                serde_json::json!({
                    "machine": m,
                    "health_score": (*score * 10.0).round() / 10.0,
                    "converged_pct": (*conv * 10.0).round() / 10.0,
                    "drifted_pct": (*drift * 10.0).round() / 10.0,
                    "failed_pct": (*fail * 10.0).round() / 10.0,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({"health_scores": entries}))
                .unwrap_or_default()
        );
    } else {
        println!("=== Fleet Machine Health Score ===");
        if rows.is_empty() {
            println!("  No machine state found.");
        }
        for (m, score, conv, drift, fail) in &rows {
            println!(
                "  {m}: score={score:.1}, converged={conv:.1}%, drifted={drift:.1}%, failed={fail:.1}%",
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{age_secs, parse_rfc3339_to_epoch, staleness_row};

    #[test]
    fn rfc3339_epoch_origin_is_zero() {
        assert_eq!(parse_rfc3339_to_epoch("1970-01-01T00:00:00"), Some(0));
    }

    #[test]
    fn rfc3339_length_boundary_is_nineteen_chars() {
        assert_eq!(parse_rfc3339_to_epoch("1970-01-01T00:00:0"), None);
        assert_eq!(parse_rfc3339_to_epoch("1970-01-01T00:00:00"), Some(0));
    }

    #[test]
    fn rfc3339_computes_known_instants() {
        assert_eq!(
            parse_rfc3339_to_epoch("2000-01-01T00:00:00Z"),
            Some(946_684_800)
        );
        assert_eq!(
            parse_rfc3339_to_epoch("2024-03-01T12:30:45Z"),
            Some(1_709_296_245)
        );
    }

    #[test]
    fn rfc3339_time_of_day_units_are_hours_minutes_seconds() {
        assert_eq!(
            parse_rfc3339_to_epoch("1970-01-02T01:02:03"),
            Some(86_400 + 3_600 + 120 + 3)
        );
        assert_eq!(parse_rfc3339_to_epoch("1970-01-01T00:59:59"), Some(3_599));
    }

    #[test]
    fn rfc3339_month_boundaries_include_december() {
        assert_eq!(
            parse_rfc3339_to_epoch("1970-02-01T00:00:00"),
            Some(31 * 86_400)
        );
        assert_eq!(
            parse_rfc3339_to_epoch("1970-12-31T23:59:59"),
            Some(364 * 86_400 + 86_399)
        );
    }

    #[test]
    fn rfc3339_leap_day_follows_century_and_400_rules() {
        let feb_to_mar = |y: &str| {
            let feb = parse_rfc3339_to_epoch(&format!("{y}-02-28T00:00:00")).unwrap();
            let mar = parse_rfc3339_to_epoch(&format!("{y}-03-01T00:00:00")).unwrap();
            mar - feb
        };
        // 2100 is not a leap year (century, not divisible by 400).
        assert_eq!(feb_to_mar("2100"), 86_400);
        // 2000 is a leap year (divisible by 400).
        assert_eq!(feb_to_mar("2000"), 2 * 86_400);
    }

    #[test]
    fn rfc3339_rejects_non_numeric_fields() {
        assert_eq!(parse_rfc3339_to_epoch("abcd-01-01T00:00:00"), None);
        assert_eq!(parse_rfc3339_to_epoch("1970-0x-01T00:00:00"), None);
    }

    #[test]
    fn rfc3339_known_instant_matches_date_utility() {
        // Reference: `date -u -d 2026-12-22T10:04:07Z +%s`
        assert_eq!(
            parse_rfc3339_to_epoch("2026-12-22T10:04:07Z"),
            Some(1_797_933_847)
        );
    }

    #[test]
    fn rfc3339_rejects_month_outside_one_to_twelve() {
        // The month 13 case panicked on the old 12-entry table index.
        for m in ["00", "13", "99"] {
            assert_eq!(
                parse_rfc3339_to_epoch(&format!("2026-{m}-10T00:00:00Z")),
                None
            );
        }
    }

    #[test]
    fn rfc3339_rejects_day_zero_and_day_past_month_end() {
        // Day 00 underflowed `day - 1` on the old code.
        assert_eq!(parse_rfc3339_to_epoch("2026-05-00T00:00:00Z"), None);
        assert_eq!(parse_rfc3339_to_epoch("2026-05-99T00:00:00Z"), None);
        assert_eq!(parse_rfc3339_to_epoch("2026-04-31T00:00:00Z"), None);
        assert_eq!(parse_rfc3339_to_epoch("2026-06-31T00:00:00Z"), None);
        assert_eq!(parse_rfc3339_to_epoch("2026-11-31T00:00:00Z"), None);
        assert!(parse_rfc3339_to_epoch("2026-05-31T00:00:00Z").is_some());
    }

    #[test]
    fn rfc3339_february_twenty_ninth_depends_on_leap_year() {
        // Reference: `date -u -d 2024-02-29T00:00:00Z +%s`
        assert_eq!(
            parse_rfc3339_to_epoch("2024-02-29T00:00:00Z"),
            Some(1_709_164_800)
        );
        assert_eq!(parse_rfc3339_to_epoch("2026-02-29T00:00:00Z"), None);
        assert_eq!(parse_rfc3339_to_epoch("2100-02-29T00:00:00Z"), None);
        assert!(parse_rfc3339_to_epoch("2000-02-29T00:00:00Z").is_some());
    }

    #[test]
    fn rfc3339_first_and_last_day_of_year() {
        // References: `date -u -d 2026-01-01T00:00:00Z +%s` and
        // `date -u -d 2026-12-31T23:59:59Z +%s`
        assert_eq!(
            parse_rfc3339_to_epoch("2026-01-01T00:00:00Z"),
            Some(1_767_225_600)
        );
        assert_eq!(
            parse_rfc3339_to_epoch("2026-12-31T23:59:59Z"),
            Some(1_798_761_599)
        );
        assert_eq!(parse_rfc3339_to_epoch("2026-12-32T00:00:00Z"), None);
    }

    #[test]
    fn rfc3339_rejects_time_fields_out_of_range() {
        assert_eq!(parse_rfc3339_to_epoch("2026-05-15T24:00:00Z"), None);
        assert_eq!(parse_rfc3339_to_epoch("2026-05-15T00:60:00Z"), None);
        assert_eq!(parse_rfc3339_to_epoch("2026-05-15T00:00:61Z"), None);
        assert!(parse_rfc3339_to_epoch("2026-05-15T23:59:60Z").is_some());
    }

    #[test]
    fn age_is_unknown_for_an_unreadable_date_and_zero_for_a_future_one() {
        assert_eq!(age_secs("2020-02-30T00:00:00Z", 1_800_000_000), None);
        assert_eq!(age_secs("not a date", 1_800_000_000), None);
        assert_eq!(age_secs("1970-01-02T00:00:00Z", 86_460), Some(60));
        assert_eq!(age_secs("1970-01-02T00:00:00Z", 60), Some(0));
    }

    #[test]
    fn a_lock_with_an_impossible_date_is_stale_with_no_age() {
        let dir = tempfile::tempdir().unwrap();
        let mut lock = crate::core::state::new_lock("web", "web");
        lock.generated_at = "2020-02-30T00:00:00Z".to_string();
        crate::core::state::save_lock(dir.path(), &lock).unwrap();
        let row = staleness_row(dir.path(), "web", 1_800_000_000).unwrap();
        assert_eq!((row.2, row.3), (None, true));

        lock.generated_at = "2027-01-15T07:00:00Z".to_string();
        crate::core::state::save_lock(dir.path(), &lock).unwrap();
        let row = staleness_row(dir.path(), "web", 1_800_000_000).unwrap();
        assert_eq!((row.2, row.3), (Some(3600), false));
    }

    #[test]
    fn the_freshness_score_refuses_an_impossible_month() {
        let bad = "2026-13-01T00:00:00Z";
        assert_eq!(
            crate::cli::status_security::parse_rfc3339_to_epoch(bad),
            None
        );
        assert_eq!(
            crate::cli::status_security::freshness_score(bad, 1_800_000_000),
            0
        );
    }

    #[test]
    fn rfc3339_extreme_years_return_without_panic() {
        // Pre-1970 values are not pinned here; the call must simply return.
        let _ = parse_rfc3339_to_epoch("0000-01-01T00:00:00Z");
        let _ = parse_rfc3339_to_epoch("1969-12-31T23:59:59Z");
        assert!(parse_rfc3339_to_epoch("9999-12-31T23:59:59Z").is_some());
    }
}
