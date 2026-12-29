#![allow(clippy::field_reassign_with_default)]
//! FJ-2800/013/005: Scoring, state management, and codegen falsification.
//!
//! Demonstrates Popperian rejection criteria for:
//! - ForjarScore v2 static + runtime scoring
//! - State lock file save/load roundtrip with BLAKE3 integrity
//! - Codegen dispatch (check/apply/state_query scripts)
//! - Process locking
//! - CIS Ubuntu 22.04 compliance pack
//!
//! Usage: cargo run --example scoring_state_falsification

use forjar::core::cis_ubuntu_pack::{cis_ubuntu_2204_pack, severity_summary};
use forjar::core::codegen::{apply_script, check_script, state_query_script};
use forjar::core::scoring::{compute, format_score_report, score_bar, RuntimeData, ScoringInput};
use forjar::core::state;
use forjar::core::state::integrity;
use forjar::core::types::{ForjarConfig, Resource, ResourceType};

fn report(label: &str, ok_word: &str, fail_word: &str, ok: bool) {
    println!(
        "  {label}: {} {}",
        if ok { ok_word } else { fail_word },
        if ok { "✓" } else { "✗ FALSIFIED" }
    );
    assert!(ok);
}

fn verify_scoring() {
    println!("\n[FJ-2800] ForjarScore v2:");
    let config = ForjarConfig {
        version: "1.0".into(),
        name: "test-recipe".into(),
        ..Default::default()
    };
    let input = ScoringInput {
        status: "qualified".into(),
        idempotency: "strong".into(),
        budget_ms: 0,
        runtime: None,
        raw_yaml: Some(String::new()),
    };
    let result = compute(&config, &input);
    report(
        "Static-only scoring works",
        "yes",
        "no",
        result.static_composite > 0 && result.runtime_grade.is_none(),
    );
    println!("  Static grade: {}", result.static_grade);
    println!("  Score bar: {}", score_bar(result.static_composite));

    let input_rt = ScoringInput {
        budget_ms: 5000,
        runtime: Some(RuntimeData {
            validate_pass: true,
            plan_pass: true,
            first_apply_pass: true,
            second_apply_pass: true,
            zero_changes_on_reapply: true,
            hash_stable: true,
            all_resources_converged: true,
            state_lock_written: true,
            warning_count: 0,
            changed_on_reapply: 0,
            first_apply_ms: 100,
            second_apply_ms: 50,
        }),
        ..input
    };
    let result_rt = compute(&config, &input_rt);
    report(
        "Runtime grade present",
        "yes",
        "no",
        result_rt.runtime_grade.is_some(),
    );
    println!("{}", format_score_report(&result_rt));
}

fn verify_state_lock() {
    println!("[FJ-013] State Lock Roundtrip:");
    let dir = tempfile::tempdir().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    let lock = state::new_lock("web", "web-01");
    state::save_lock(&state_dir, &lock).unwrap();
    let loaded = state::load_lock(&state_dir, "web").unwrap();
    report(
        "Save/load roundtrip",
        "pass",
        "fail",
        loaded.as_ref().is_some_and(|l| l.machine == "web"),
    );

    let integrity_results = integrity::verify_state_integrity(&state_dir);
    report(
        "BLAKE3 integrity",
        "pass",
        "fail",
        !integrity::has_errors(&integrity_results),
    );

    state::acquire_process_lock(&state_dir).unwrap();
    state::release_process_lock(&state_dir);
    report(
        "Process lock acquire/release",
        "pass",
        "fail",
        !state_dir.join(".forjar.lock").exists(),
    );
}

fn verify_codegen_and_cis() {
    println!("\n[FJ-005] Codegen Dispatch:");
    let mut pkg = Resource::default();
    pkg.resource_type = ResourceType::Package;
    pkg.packages = vec!["nginx".into()];
    let cg_ok = !check_script(&pkg).unwrap().is_empty()
        && !apply_script(&pkg).unwrap().is_empty()
        && !state_query_script(&pkg).unwrap().is_empty();
    report("Package scripts generated", "yes", "no", cg_ok);

    let mut recipe = Resource::default();
    recipe.resource_type = ResourceType::Recipe;
    report(
        "Recipe type rejects codegen",
        "yes",
        "no",
        check_script(&recipe).is_err(),
    );

    println!("\n[FJ-3206] CIS Ubuntu 22.04 Pack:");
    let pack = cis_ubuntu_2204_pack();
    let (errors, warnings, info) = severity_summary(&pack);
    report(
        "24 rules, severity distribution",
        "correct",
        "wrong",
        pack.rules.len() == 24 && errors >= 12 && warnings >= 8 && info >= 1,
    );
    println!("  Errors: {errors}, Warnings: {warnings}, Info: {info}");
}

fn main() {
    println!("Forjar Scoring / State / Codegen Falsification");
    println!("{}", "=".repeat(60));

    verify_scoring();
    verify_state_lock();
    verify_codegen_and_cis();

    println!("\n{}", "=".repeat(60));
    println!("All scoring/state/codegen criteria survived.");
}
