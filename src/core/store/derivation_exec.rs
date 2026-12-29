//! FJ-1342–FJ-1343: Derivation lifecycle executor.
//!
//! Implements the 10-step derivation lifecycle from spec §10.3:
//! 1. Resolve inputs (store hashes or resource references)
//! 2. Compute closure hash
//! 3. Check store (hit = substitute, skip build)
//! 4. Create pepita namespace
//! 5. Bind inputs read-only
//! 6. Execute bashrs script (writes $out)
//! 7. hash_directory($out)
//! 8. Atomic move to store
//! 9. Write meta.yaml (closure, provenance)
//! 10. Destroy namespace
//!
//! Steps 4–10 reuse the sandbox lifecycle from sandbox_exec.

use super::derivation::{
    collect_input_hashes, derivation_closure_hash, validate_derivation, Derivation,
    DerivationResult,
};
use super::sandbox_exec::{plan_sandbox_build, simulate_sandbox_build, SandboxPlan};
use super::sandbox_run;
use crate::core::types::Machine;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A single step in the derivation lifecycle.
#[derive(Debug, Clone, PartialEq)]
pub struct DerivationStep {
    /// Step number (1-based)
    pub step: u8,
    /// Human-readable description
    pub description: String,
    /// Whether this step was skipped (e.g., store hit)
    pub skipped: bool,
}

/// Full derivation execution plan.
#[derive(Debug, Clone, PartialEq)]
pub struct DerivationPlan {
    /// Ordered lifecycle steps
    pub steps: Vec<DerivationStep>,
    /// Closure hash for this derivation
    pub closure_hash: String,
    /// Whether the store already has this derivation (hit = skip build)
    pub store_hit: bool,
    /// Sandbox plan (None if store hit)
    pub sandbox_plan: Option<SandboxPlan>,
    /// Resolved input paths
    pub input_paths: BTreeMap<String, PathBuf>,
}

fn push_skipped_build_steps(steps: &mut Vec<DerivationStep>) {
    for (i, desc) in [
        "Create pepita namespace",
        "Bind inputs read-only",
        "Execute bashrs script",
        "Compute output hash",
        "Atomic move to store",
        "Write meta.yaml",
        "Destroy namespace",
    ]
    .iter()
    .enumerate()
    {
        steps.push(DerivationStep {
            step: (i + 4) as u8,
            description: desc.to_string(),
            skipped: true,
        });
    }
}

fn push_active_build_steps(
    steps: &mut Vec<DerivationStep>,
    namespace_id: &str,
    input_count: usize,
) {
    let entries: [(u8, String); 7] = [
        (4, format!("Create pepita namespace ({namespace_id})")),
        (5, format!("Bind {input_count} input(s) read-only")),
        (
            6,
            "Execute bashrs-purified build script — refused by name until sandbox execution exists (#410)"
                .to_string(),
        ),
        (
            7,
            "Compute BLAKE3 hash of $out directory — implemented by sandbox_seal::seal_output; NOT EXECUTED: no execution path calls it while execute_sandbox_plan refuses (#410)"
                .to_string(),
        ),
        (
            8,
            "Atomic move output to <store>/<hash>/content — implemented by sandbox_seal::seal_output; NOT EXECUTED: no execution path calls it while execute_sandbox_plan refuses (#410)"
                .to_string(),
        ),
        (9, "Write meta.yaml with closure + provenance".to_string()),
        (10, "Destroy namespace and clean up".to_string()),
    ];
    for (step, description) in entries {
        steps.push(DerivationStep {
            step,
            description,
            skipped: false,
        });
    }
}

/// Plan the full derivation lifecycle.
///
/// Resolves inputs, computes closure hash, checks for store hit,
/// and generates the sandbox build plan if needed.
pub fn plan_derivation(
    derivation: &Derivation,
    resolved_resources: &BTreeMap<String, String>,
    local_store_entries: &[String],
    store_dir: &Path,
) -> Result<DerivationPlan, String> {
    let errors = validate_derivation(derivation);
    if !errors.is_empty() {
        return Err(format!("derivation validation: {}", errors.join("; ")));
    }

    let input_hashes = collect_input_hashes(derivation, resolved_resources)?;
    let input_paths: BTreeMap<String, PathBuf> = input_hashes
        .iter()
        .map(|(name, hash)| {
            let hash_bare = hash.strip_prefix("blake3:").unwrap_or(hash);
            (name.clone(), store_dir.join(hash_bare).join("content"))
        })
        .collect();
    let closure_hash = derivation_closure_hash(derivation, &input_hashes);
    let store_hit = local_store_entries.contains(&closure_hash);

    let mut steps = vec![
        DerivationStep {
            step: 1,
            description: format!("Resolve {} input(s)", input_hashes.len()),
            skipped: false,
        },
        DerivationStep {
            step: 2,
            description: format!(
                "Compute closure hash: {}",
                &closure_hash[..32.min(closure_hash.len())]
            ),
            skipped: false,
        },
        DerivationStep {
            step: 3,
            description: if store_hit {
                "Store HIT — skip build (substitute)".to_string()
            } else {
                "Store MISS — build required".to_string()
            },
            skipped: false,
        },
    ];

    if store_hit {
        push_skipped_build_steps(&mut steps);
        return Ok(DerivationPlan {
            steps,
            closure_hash,
            store_hit: true,
            sandbox_plan: None,
            input_paths,
        });
    }

    let sandbox_config = derivation
        .sandbox
        .clone()
        .unwrap_or_else(default_sandbox_config);
    let sandbox_plan = plan_sandbox_build(
        &sandbox_config,
        &closure_hash,
        &input_paths,
        &derivation.script,
        store_dir,
    );
    push_active_build_steps(&mut steps, &sandbox_plan.namespace_id, input_paths.len());

    Ok(DerivationPlan {
        steps,
        closure_hash,
        store_hit: false,
        sandbox_plan: Some(sandbox_plan),
        input_paths,
    })
}

/// Simulate derivation execution (dry-run).
///
/// Produces a DerivationResult without creating namespaces or mounts.
pub fn simulate_derivation(
    derivation: &Derivation,
    resolved_resources: &BTreeMap<String, String>,
    local_store_entries: &[String],
    store_dir: &Path,
) -> Result<DerivationResult, String> {
    let input_hashes = collect_input_hashes(derivation, resolved_resources)?;
    let closure_hash = derivation_closure_hash(derivation, &input_hashes);

    // Check for store hit
    if local_store_entries.contains(&closure_hash) {
        let hash_bare = closure_hash
            .strip_prefix("blake3:")
            .unwrap_or(&closure_hash);
        return Ok(DerivationResult {
            store_hash: closure_hash.clone(),
            store_path: format!("{}/{hash_bare}/content", store_dir.display()),
            input_closure: input_hashes.values().cloned().collect(),
            closure_hash,
            derivation_depth: 1,
        });
    }

    // Simulate sandbox build
    let input_paths: BTreeMap<String, PathBuf> = input_hashes
        .iter()
        .map(|(name, hash)| {
            let hash_bare = hash.strip_prefix("blake3:").unwrap_or(hash);
            (name.clone(), store_dir.join(hash_bare).join("content"))
        })
        .collect();

    let sandbox_config = derivation
        .sandbox
        .clone()
        .unwrap_or_else(default_sandbox_config);

    let result = simulate_sandbox_build(
        &sandbox_config,
        &closure_hash,
        &input_paths,
        &derivation.script,
        store_dir,
    );

    Ok(DerivationResult {
        store_hash: result.output_hash.clone(),
        store_path: result.store_path,
        input_closure: input_hashes.values().cloned().collect(),
        closure_hash,
        derivation_depth: 1,
    })
}

/// Execute a DAG of derivations in topological order.
///
/// Returns results for each derivation, building only what's needed.
pub fn execute_derivation_dag(
    derivations: &BTreeMap<String, Derivation>,
    topo_order: &[String],
    initial_resources: &BTreeMap<String, String>,
    local_store_entries: &[String],
    store_dir: &Path,
) -> Result<BTreeMap<String, DerivationResult>, String> {
    let mut results = BTreeMap::new();
    let mut resolved = initial_resources.clone();

    for name in topo_order {
        let derivation = derivations
            .get(name)
            .ok_or_else(|| format!("derivation '{name}' not found in DAG"))?;

        let result = simulate_derivation(derivation, &resolved, local_store_entries, store_dir)?;

        // Make this derivation's output available to downstream derivations
        resolved.insert(name.clone(), result.store_hash.clone());
        results.insert(name.clone(), result);
    }

    Ok(results)
}

/// Execute a DAG of derivations with dry_run control.
///
/// When `dry_run` is true, uses `simulate_derivation()` (no real execution).
/// When `dry_run` is false, uses `sandbox_run::execute_sandbox_plan()` for
/// cache-miss derivations, returning store hits directly.
pub fn execute_derivation_dag_live(
    derivations: &BTreeMap<String, Derivation>,
    topo_order: &[String],
    initial_resources: &BTreeMap<String, String>,
    local_store_entries: &[String],
    store_dir: &Path,
    dry_run: bool,
) -> Result<BTreeMap<String, DerivationResult>, String> {
    if dry_run {
        return execute_derivation_dag(
            derivations,
            topo_order,
            initial_resources,
            local_store_entries,
            store_dir,
        );
    }

    let machine = local_machine();
    let mut results = BTreeMap::new();
    let mut resolved = initial_resources.clone();

    for name in topo_order {
        let derivation = derivations
            .get(name)
            .ok_or_else(|| format!("derivation '{name}' not found in DAG"))?;

        let plan = plan_derivation(derivation, &resolved, local_store_entries, store_dir)?;

        let result = if plan.store_hit {
            // Store hit — return cached result without building
            simulate_derivation(derivation, &resolved, local_store_entries, store_dir)?
        } else {
            // Cache miss — execute via sandbox_run
            execute_derivation_live(derivation, &plan, &machine, store_dir)?
        };

        resolved.insert(name.clone(), result.store_hash.clone());
        results.insert(name.clone(), result);
    }

    Ok(results)
}

/// Execute a single derivation via sandbox_run for cache misses.
fn execute_derivation_live(
    derivation: &Derivation,
    plan: &DerivationPlan,
    machine: &Machine,
    store_dir: &Path,
) -> Result<DerivationResult, String> {
    let sandbox_plan = plan
        .sandbox_plan
        .as_ref()
        .ok_or("no sandbox plan for cache miss")?;

    let exec_result = sandbox_run::execute_sandbox_plan(
        sandbox_plan,
        &derivation.script,
        machine,
        store_dir,
        Some(600),
    )?;

    Ok(DerivationResult {
        store_hash: exec_result.output_hash.clone(),
        store_path: exec_result.store_path,
        input_closure: plan
            .input_paths
            .values()
            .map(|p| p.display().to_string())
            .collect(),
        closure_hash: plan.closure_hash.clone(),
        derivation_depth: 1,
    })
}

fn local_machine() -> Machine {
    Machine {
        hostname: "localhost".to_string(),
        addr: "127.0.0.1".to_string(),
        user: "root".to_string(),
        arch: std::env::consts::ARCH.to_string(),
        ssh_key: None,
        roles: Vec::new(),
        transport: None,
        container: None,
        pepita: None,
        cost: 0,
        allowed_operators: vec![],
    }
}

/// Default sandbox config for derivations without explicit sandbox settings.
fn default_sandbox_config() -> super::sandbox::SandboxConfig {
    super::sandbox::SandboxConfig {
        level: super::sandbox::SandboxLevel::Minimal,
        memory_mb: 2048,
        cpus: 4.0,
        timeout: 600,
        bind_mounts: Vec::new(),
        env: Vec::new(),
    }
}

/// Check if a derivation plan was a store hit (no build needed).
pub fn is_store_hit(plan: &DerivationPlan) -> bool {
    plan.store_hit
}

/// Count skipped steps in a plan.
pub fn skipped_steps(plan: &DerivationPlan) -> usize {
    plan.steps.iter().filter(|s| s.skipped).count()
}
