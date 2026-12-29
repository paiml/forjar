//! FJ-045/046/1280/3107: SAT solver, minimal changeset, state reconstruction,
//! and rulebook event log falsification.
//!
//! Demonstrates Popperian rejection criteria for:
//! - SAT-based dependency verification (satisfiable/unsatisfiable)
//! - Minimal changeset computation with dependency propagation
//! - Event-sourced state reconstruction from JSONL
//! - Rulebook event log append/read cycle
//!
//! Usage: cargo run --example sat_changeset_falsification

use forjar::core::planner::minimal_changeset::{compute_minimal_changeset, verify_minimality};
use forjar::core::planner::sat_deps::{build_sat_problem, solve, SatProblem, SatResult};
use forjar::core::state::reconstruct;
use forjar::core::state::rulebook_log;
use forjar::core::types::*;
use std::collections::{BTreeMap, HashMap};

fn report(label: &str, ok_word: &str, fail_word: &str, ok: bool) {
    println!(
        "  {label}: {} {}",
        if ok { ok_word } else { fail_word },
        if ok { "✓" } else { "✗ FALSIFIED" }
    );
    assert!(ok);
}

fn verify_sat_solver() {
    println!("\n[FJ-045] SAT Dependency Solver:");
    let resources = vec!["A".into(), "B".into(), "C".into()];
    let deps = vec![("B".into(), "A".into()), ("C".into(), "B".into())];
    let result = solve(&build_sat_problem(&resources, &deps));
    report(
        "Linear chain satisfiable",
        "yes",
        "no",
        matches!(result, SatResult::Satisfiable { .. }),
    );
    if let SatResult::Satisfiable { assignment } = &result {
        let pairs: Vec<_> = assignment.iter().map(|(k, v)| format!("{k}={v}")).collect();
        println!("  Assignment: {}", pairs.join(", "));
    }

    let mut var_names = BTreeMap::new();
    var_names.insert(1, "conflicting-pkg".into());
    let contra = SatProblem {
        num_vars: 1,
        clauses: vec![vec![1], vec![-1]],
        var_names,
    };
    report(
        "Contradiction detected",
        "yes",
        "no",
        matches!(solve(&contra), SatResult::Unsatisfiable { .. }),
    );
}

fn verify_minimal_changeset() {
    println!("\n[FJ-046] Minimal Changeset:");
    let resources = vec![
        ("nginx".into(), "web".into(), "h-nginx-new".into()),
        ("mysql".into(), "db".into(), "h-mysql".into()),
        ("app".into(), "web".into(), "h-app".into()),
    ];
    let mut locks = BTreeMap::new();
    locks.insert("nginx@web".into(), "h-nginx-old".into());
    locks.insert("mysql@db".into(), "h-mysql".into());
    locks.insert("app@web".into(), "h-app".into());
    let deps = vec![("app".into(), "nginx".into())];

    let changeset = compute_minimal_changeset(&resources, &locks, &deps);
    report(
        "Dependency propagation",
        "correct",
        "wrong",
        changeset.changes_needed == 2 && changeset.changes_skipped == 1,
    );
    println!(
        "  Needed: {}, Skipped: {}, Total: {}",
        changeset.changes_needed, changeset.changes_skipped, changeset.total_resources
    );
    report(
        "Provably minimal",
        "yes",
        "no",
        verify_minimality(&changeset),
    );
}

fn verify_state_reconstruction() {
    println!("\n[FJ-1280] State Reconstruction:");
    let dir = tempfile::tempdir().unwrap();
    let state_dir = dir.path().join("state");
    let machine_dir = state_dir.join("web");
    std::fs::create_dir_all(&machine_dir).unwrap();
    let events = [
        serde_json::json!({
            "ts": "2026-03-09T10:00:00Z", "event": "resource_converged",
            "machine": "web", "resource": "nginx", "duration_seconds": 1.5, "hash": "h-nginx"
        }),
        serde_json::json!({
            "ts": "2026-03-09T10:01:00Z", "event": "resource_converged",
            "machine": "web", "resource": "app", "duration_seconds": 0.5, "hash": "h-app"
        }),
        serde_json::json!({
            "ts": "2026-03-09T12:00:00Z", "event": "drift_detected",
            "machine": "web", "resource": "nginx",
            "expected_hash": "h-nginx", "actual_hash": "h-nginx-drifted"
        }),
    ];
    let content: String = events.iter().map(|e| e.to_string() + "\n").collect();
    std::fs::write(machine_dir.join("events.jsonl"), content).unwrap();

    let lock_pre = reconstruct::reconstruct_at(&state_dir, "web", "2026-03-09T11:00:00Z").unwrap();
    report(
        "Pre-drift reconstruction",
        "correct",
        "wrong",
        lock_pre.resources["nginx"].status == ResourceStatus::Converged
            && lock_pre.resources.len() == 2,
    );
    let lock_post = reconstruct::reconstruct_at(&state_dir, "web", "2026-03-09T23:59:59Z").unwrap();
    report(
        "Post-drift reconstruction",
        "correct",
        "wrong",
        lock_post.resources["nginx"].status == ResourceStatus::Drifted
            && lock_post.resources["nginx"].hash == "h-nginx-drifted",
    );
}

fn verify_rulebook_log() {
    println!("\n[FJ-3107] Rulebook Event Log:");
    let log_dir = tempfile::tempdir().unwrap();
    let event = InfraEvent {
        event_type: EventType::FileChanged,
        timestamp: "2026-03-09T12:00:00Z".into(),
        machine: Some("web-01".into()),
        payload: HashMap::new(),
    };
    let entry = rulebook_log::make_entry(&event, "config-repair", "apply", true, None);
    rulebook_log::append_entry(log_dir.path(), &entry).unwrap();
    let entry2 = rulebook_log::make_entry(
        &event,
        "notify-slack",
        "notify",
        false,
        Some("webhook timeout".into()),
    );
    rulebook_log::append_entry(log_dir.path(), &entry2).unwrap();

    let entries = rulebook_log::read_entries(log_dir.path()).unwrap();
    report(
        "Append/read roundtrip",
        "pass",
        "fail",
        entries.len() == 2 && entries[0].success && !entries[1].success,
    );
    println!(
        "  Entries: {} (success: {}, failed: {})",
        entries.len(),
        entries.iter().filter(|e| e.success).count(),
        entries.iter().filter(|e| !e.success).count()
    );
}

fn main() {
    println!("Forjar SAT / Changeset / Reconstruct / Rulebook Falsification");
    println!("{}", "=".repeat(60));

    verify_sat_solver();
    verify_minimal_changeset();
    verify_state_reconstruction();
    verify_rulebook_log();

    println!("\n{}", "=".repeat(60));
    println!("All SAT/changeset/reconstruct/rulebook criteria survived.");
}
