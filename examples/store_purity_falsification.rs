//! FJ-1305/1329/1307/1304/1345: Store purity, reproducibility, closure,
//! reference scanning, and diff falsification.
//!
//! Demonstrates Popperian rejection criteria for:
//! - Purity classification (Pure/Pinned/Constrained/Impure)
//! - Reproducibility scoring with grade thresholds
//! - Input closure tracking with transitive dependencies
//! - Reference scanning for store path hashes
//! - Store diff and sync plan computation
//!
//! Usage: cargo run --example store_purity_falsification

use forjar::core::store::closure::{all_closures, closure_hash, input_closure, ResourceInputs};
use forjar::core::store::meta::{new_meta, read_meta, write_meta, Provenance};
use forjar::core::store::purity::{
    classify, level_label, recipe_purity, PurityLevel, PuritySignals,
};
use forjar::core::store::reference::{is_valid_blake3_hash, scan_file_refs};
use forjar::core::store::repro_score::{compute_score, grade, ReproInput};
use forjar::core::store::store_diff::{build_sync_plan, compute_diff};
use std::collections::{BTreeMap, BTreeSet};

fn mk_signals(version: bool, store: bool, sandbox: bool, curl: bool) -> PuritySignals {
    PuritySignals {
        has_version: version,
        has_store: store,
        has_sandbox: sandbox,
        has_curl_pipe: curl,
        dep_levels: vec![],
    }
}

fn verify_purity_and_repro() {
    println!("\n[FJ-1305] Purity Classification:");
    let levels = [
        ("sandbox-pkg", mk_signals(true, true, true, false)),
        ("pinned-pkg", mk_signals(true, true, false, false)),
        ("floating-pkg", mk_signals(false, false, false, false)),
        ("curl-pkg", mk_signals(true, true, true, true)),
    ];
    for (name, signals) in &levels {
        println!("  {name}: {}", level_label(classify(name, signals).level));
    }
    let recipe_levels: Vec<PurityLevel> =
        levels.iter().map(|(n, s)| classify(n, s).level).collect();
    let recipe = recipe_purity(&recipe_levels);
    let purity_ok = recipe == PurityLevel::Impure;
    println!(
        "  Recipe purity: {} {}",
        level_label(recipe),
        if purity_ok { "✓" } else { "✗ FALSIFIED" }
    );
    assert!(purity_ok);

    println!("\n[FJ-1329] Reproducibility Scoring:");
    let inputs = [
        ReproInput {
            name: "pure-pkg".into(),
            purity: PurityLevel::Pure,
            has_store: true,
            has_lock_pin: true,
        },
        ReproInput {
            name: "pinned-pkg".into(),
            purity: PurityLevel::Pinned,
            has_store: true,
            has_lock_pin: false,
        },
    ];
    let score = compute_score(&inputs);
    let repro_ok = score.composite > 0.0 && grade(score.composite) != "F";
    println!(
        "  Score: {:.1}/100 (Grade {}) {}",
        score.composite,
        grade(score.composite),
        if repro_ok { "✓" } else { "✗ FALSIFIED" }
    );
    assert!(repro_ok);
}

fn verify_input_closure() {
    println!("\n[FJ-1307] Input Closure:");
    let mut graph = BTreeMap::new();
    for (name, hash, deps) in [
        ("base", "h-base", vec![]),
        ("lib", "h-lib", vec!["base".into()]),
        ("app", "h-app", vec!["lib".into()]),
    ] {
        graph.insert(
            name.into(),
            ResourceInputs {
                input_hashes: vec![hash.into()],
                depends_on: deps,
            },
        );
    }

    let closure = input_closure("app", &graph);
    let closure_ok = closure.len() == 3;
    println!(
        "  app closure: {} inputs {}",
        closure.len(),
        if closure_ok { "✓" } else { "✗ FALSIFIED" }
    );
    assert!(closure_ok);

    let hash = closure_hash(&closure);
    let hash_ok = !hash.is_empty() && closure_hash(&closure) == hash;
    println!(
        "  Closure hash deterministic: {} {}",
        if hash_ok { "yes" } else { "no" },
        if hash_ok { "✓" } else { "✗ FALSIFIED" }
    );
    assert!(hash_ok);
    println!(
        "  All closures computed: {} resources",
        all_closures(&graph).len()
    );
}

fn verify_ref_scanning() {
    println!("\n[FJ-1304] Reference Scanning:");
    let store_hash = format!("blake3:{}", "a".repeat(64));
    let valid_ok = is_valid_blake3_hash(&store_hash);
    println!(
        "  Valid hash detection: {} {}",
        if valid_ok { "yes" } else { "no" },
        if valid_ok { "✓" } else { "✗ FALSIFIED" }
    );
    assert!(valid_ok);

    let content = format!("dep: {store_hash}");
    let known = BTreeSet::from([store_hash.clone()]);
    let ref_ok = scan_file_refs(content.as_bytes(), &known).contains(&store_hash);
    println!(
        "  Reference found in content: {} {}",
        if ref_ok { "yes" } else { "no" },
        if ref_ok { "✓" } else { "✗ FALSIFIED" }
    );
    assert!(ref_ok);
}

fn verify_store_metadata() {
    println!("\n[FJ-1301] Store Metadata:");
    let dir = tempfile::tempdir().unwrap();
    let entry_dir = dir.path().join("store/entry");
    let meta = new_meta("sh1", "rh1", &["h1".into()], "x86_64", "apt");
    write_meta(&entry_dir, &meta).unwrap();
    let loaded = read_meta(&entry_dir).unwrap();
    let meta_ok = loaded.store_hash == "sh1" && loaded.provider == "apt";
    println!(
        "  Write/read roundtrip: {} {}",
        if meta_ok { "pass" } else { "fail" },
        if meta_ok { "✓" } else { "✗ FALSIFIED" }
    );
    assert!(meta_ok);
}

fn verify_store_diff() {
    println!("\n[FJ-1345] Store Diff:");
    let mut meta_diff = new_meta("sh2", "rh2", &[], "x86_64", "apt");
    meta_diff.provenance = Some(Provenance {
        origin_provider: "apt".into(),
        origin_ref: Some("nginx".into()),
        origin_hash: Some("h-old".into()),
        derived_from: None,
        derivation_depth: 0,
    });
    let diff = compute_diff(&meta_diff, Some("h-new"));
    let diff_ok = diff.upstream_changed;
    println!(
        "  Upstream change detected: {} {}",
        if diff_ok { "yes" } else { "no" },
        if diff_ok { "✓" } else { "✗ FALSIFIED" }
    );
    assert!(diff_ok);

    let plan = build_sync_plan(&[(meta_diff, Some("h-new".into()))]);
    let plan_ok = plan.total_steps == 1 && plan.re_imports.len() == 1;
    println!(
        "  Sync plan: {} re-imports {}",
        plan.re_imports.len(),
        if plan_ok { "✓" } else { "✗ FALSIFIED" }
    );
    assert!(plan_ok);
}

fn main() {
    println!("Forjar Store Purity / Repro / Closure / Ref Falsification");
    println!("{}", "=".repeat(60));

    verify_purity_and_repro();
    verify_input_closure();
    verify_ref_scanning();
    verify_store_metadata();
    verify_store_diff();

    println!("\n{}", "=".repeat(60));
    println!("All store purity/repro/closure/ref/diff criteria survived.");
}
