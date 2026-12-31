//! FJ-1386: Generational state snapshots — Nix-style numbered generations with instant rollback.
//!
//! An apply records a generation under `state/generations/` ONLY when the config sets
//! `policy.snapshot_generations` — at once the on-switch and the retention count; claiming
//! otherwise here is what made `undo`'s old refusal misdirect. Generations are numbered
//! sequentially (0, 1, ...) with a `current` symlink, switched atomically by rename(2).

pub(super) mod restore;

use crate::core::types::GenerationMeta;
use std::path::{Path, PathBuf};

/// Directory holding numbered generation snapshots.
pub(super) fn generations_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("generations")
}

/// Create a new generation from the current state directory contents.
/// Returns the new generation number.
///
/// GH-376: called AFTER the apply, so the snapshot pairs the state it produced
/// with the config that produced it — the pair `undo` replays. The EXPANDED
/// config, not the file path: includes and `-p` overrides are resolved in the
/// value and absent from the file.
pub(crate) fn create_generation(
    state_dir: &Path,
    config: Option<&crate::core::types::ForjarConfig>,
) -> Result<u32, String> {
    let _global = crate::core::state::hold_global_lock(state_dir)?;
    let gen_dir = generations_dir(state_dir);
    std::fs::create_dir_all(&gen_dir).map_err(|e| format!("cannot create generations dir: {e}"))?;

    let next = next_generation_number(&gen_dir)?;
    let target = gen_dir.join(next.to_string());
    std::fs::create_dir_all(&target)
        .map_err(|e| format!("cannot create generation {next}: {e}"))?;

    // Copy state files (skip generations/ and snapshots/ directories)
    restore::copy_state_to_generation(state_dir, &target)?;

    // Write metadata using GenerationMeta (FJ-2002)
    let mut meta = GenerationMeta::new(next, crate::tripwire::eventlog::now_iso8601());
    if let Some(git_ref) = crate::core::types::get_git_ref() {
        meta = meta.with_git_ref(git_ref);
    }
    // GH-376: the hash AND the body. A hash alone told `undo` nothing about the
    // state to return to, which is why it re-applied the current config instead.
    if let Some(cfg) = config {
        super::undo_replay::record_config(&mut meta, &target, cfg);
    }
    meta.forjar_version = Some(env!("CARGO_PKG_VERSION").to_string());
    let meta_yaml = meta.to_yaml()?;
    std::fs::write(target.join(".generation.yaml"), meta_yaml)
        .map_err(|e| format!("cannot write generation metadata: {e}"))?;

    // Atomically switch current symlink
    restore::atomic_symlink_switch(&gen_dir, &target)?;

    // destroy-undo-roundtrip-v1 contract: after the atomic switch, `current`
    // must resolve to the generation just created.
    debug_assert_eq!(
        current_generation(&gen_dir),
        Some(next),
        "DESTROY-UNDO-ROUNDTRIP violated: current symlink not at new generation"
    );

    Ok(next)
}

/// Rollback to a specific generation number.
pub(crate) fn rollback_to_generation(
    state_dir: &Path,
    generation: u32,
    yes: bool,
) -> Result<(), String> {
    rollback_to_generation_hook(state_dir, generation, yes, || {})
        .map_err(crate::core::error::ForjarError::into_message)
}

fn verify_generation_dir(
    gen_dir: &Path,
    generation: u32,
) -> Result<PathBuf, crate::core::error::ForjarError> {
    let target = gen_dir.join(generation.to_string());
    if !super::snapshot::is_real_dir(gen_dir) || !super::snapshot::is_real_dir(&target) {
        return Err(crate::core::error::ForjarError::other(format!(
            "generation {generation} does not exist"
        )));
    }
    Ok(target)
}

/// Core rollback implementation with a post-lock hook for deterministic TOCTOU tests.
pub(super) fn rollback_to_generation_hook(
    state_dir: &Path,
    generation: u32,
    yes: bool,
    after_locks: impl FnOnce(),
) -> Result<(), crate::core::error::ForjarError> {
    use crate::core::error::ForjarError;
    if !yes {
        return Err(ForjarError::other(
            "rollback --generation requires --yes to confirm state overwrite",
        ));
    }
    // PMAT-161 (#469): before anything is read or moved. The restore below is
    // whole-dir, so in a state dir several stacks share it reverts all of them;
    // every caller — `undo`, `rollback --generation`, `apply
    // --rollback-on-failure` — arrives here, which is why the guard is here and
    // not in any one of them.
    restore::refuse_multi_stack_restore(state_dir, Some(generation))
        .map_err(ForjarError::from_untyped)?;
    let gen_dir = generations_dir(state_dir);
    let _pre = verify_generation_dir(&gen_dir, generation)?;

    // #920: the restore replaces the state of every machine, so it runs beside
    // no other forjar. A caller that holds some of the locks keeps them.
    let _locks = crate::core::state::hold_every_machine(state_dir)?;
    let _global =
        crate::core::state::hold_global_lock(state_dir).map_err(ForjarError::from_untyped)?;
    after_locks();
    // #2517: re-check ownership, existence, and readability under the held
    // locks so a concurrent apply or gc while waiting never wipes live state.
    restore::refuse_multi_stack_restore(state_dir, Some(generation))
        .map_err(ForjarError::from_untyped)?;
    let target = verify_generation_dir(&gen_dir, generation)?;
    super::snapshot::verify_dir_readable(
        &target,
        &[".generation.yaml", super::undo_replay::APPLIED_CONFIG],
    )?;
    restore::restore_generation_to_state(&target, state_dir).map_err(ForjarError::from_untyped)?;

    // Switch current symlink
    restore::atomic_symlink_switch(&gen_dir, &target).map_err(ForjarError::from_untyped)?;

    // destroy-undo-roundtrip-v1 contract: after rollback, `current` must
    // resolve to the restored generation.
    debug_assert_eq!(
        current_generation(&gen_dir),
        Some(generation),
        "DESTROY-UNDO-ROUNDTRIP violated: current symlink not at restored generation"
    );

    println!("Rolled back to generation {generation}");
    Ok(())
}

/// List all generations with metadata.
pub(crate) fn list_generations(state_dir: &Path, json: bool) -> Result<(), String> {
    let gen_dir = generations_dir(state_dir);
    if !gen_dir.exists() {
        if json {
            println!("[]");
        } else {
            println!("No generations.");
        }
        return Ok(());
    }

    let current = current_generation(&gen_dir);
    let mut gens = collect_generations(&gen_dir)?;
    gens.sort_by_key(|(n, _)| *n);

    if json {
        print_generations_json(&gens, current, &gen_dir)?;
    } else if gens.is_empty() {
        println!("No generations.");
    } else {
        print_generations_text(&gens, current, &gen_dir);
    }
    Ok(())
}

/// Get the current generation number.
pub(crate) fn current_generation(gen_dir: &Path) -> Option<u32> {
    let current = gen_dir.join("current");
    let target = std::fs::read_link(&current).ok()?;
    let name = target.file_name()?.to_string_lossy().to_string();
    name.parse().ok()
}

/// Garbage-collect old generations, keeping only the newest `keep` entries.
///
/// PMAT-182: NOT in a state dir several stacks share. Generations are numbered
/// per STATE DIR and this sweep removes the oldest numbers by count, so in the
/// paiml/infra layout one manifest's apply deleted the generations its
/// neighbours' `undo` would have targeted — the same defect PMAT-177 fixed for
/// named snapshots, one directory over. Both sweeps now ask
/// [`state::stamp::retention::skip_note`], so a third cannot be written
/// without it and the two that exist cannot drift apart again.
///
/// The check sits AFTER the keep-count test, so a dir under its retention
/// count is silent: the note is owed to an operator whose generations are
/// being kept beyond what they asked for, not to every apply. Every caller —
/// `apply`, `destroy` and the `generation gc` verb — inherits it here, because
/// the guard is at the primitive rather than in any one of them.
pub(crate) fn gc_generations(state_dir: &Path, keep: u32, verbose: bool) {
    let gen_dir = generations_dir(state_dir);
    if !gen_dir.exists() {
        return;
    }
    let Ok(mut gens) = collect_generation_numbers(&gen_dir) else {
        return;
    };
    if gens.len() <= keep as usize {
        return;
    }
    if let Some(note) = crate::core::state::stamp::retention::skip_note(state_dir, "generation") {
        eprintln!("{note}");
        return;
    }
    gens.sort();
    let to_remove = gens.len() - keep as usize;
    for &gen_num in gens.iter().take(to_remove) {
        let path = gen_dir.join(gen_num.to_string());
        if verbose {
            eprintln!("generation gc: removing generation {gen_num}");
        }
        let _ = std::fs::remove_dir_all(path);
    }
}

// ── Internal helpers ───────────────────────────────────────────────

/// Find the next generation number by scanning existing directories.
pub(super) fn next_generation_number(gen_dir: &Path) -> Result<u32, String> {
    let nums = collect_generation_numbers(gen_dir)?;
    Ok(nums.into_iter().max().map_or(0, |m| m + 1))
}

/// Collect all generation numbers from the generations directory.
pub(super) fn collect_generation_numbers(gen_dir: &Path) -> Result<Vec<u32>, String> {
    let entries =
        std::fs::read_dir(gen_dir).map_err(|e| format!("cannot read generations dir: {e}"))?;
    Ok(entries
        .flatten()
        .filter_map(|e| e.file_name().to_string_lossy().parse::<u32>().ok())
        .collect())
}

/// Enriched generation info for display.
pub(super) struct GenInfo {
    pub(super) num: u32,
    pub(super) created_at: String,
    pub(super) action: String,
    pub(super) changes: u32,
    pub(super) resource_count: usize,
}

/// Collect generations with enriched metadata (FJ-2002).
fn collect_generations(gen_dir: &Path) -> Result<Vec<(u32, String)>, String> {
    let entries =
        std::fs::read_dir(gen_dir).map_err(|e| format!("cannot read generations dir: {e}"))?;
    let mut gens = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if let Ok(num) = name.parse::<u32>() {
            let meta_path = entry.path().join(".generation.yaml");
            let created = read_created_at(&meta_path);
            gens.push((num, created));
        }
    }
    Ok(gens)
}

/// Read enriched metadata from a generation directory.
pub(super) fn read_gen_info(gen_dir: &Path, num: u32) -> GenInfo {
    let meta_path = gen_dir.join(num.to_string()).join(".generation.yaml");
    let content = std::fs::read_to_string(&meta_path).unwrap_or_default();
    match GenerationMeta::from_yaml(&content) {
        Ok(meta) => {
            let resource_count = count_lock_resources(&gen_dir.join(num.to_string()));
            let changes = meta.total_changes();
            GenInfo {
                num,
                created_at: meta.created_at,
                action: meta.action,
                changes,
                resource_count,
            }
        }
        Err(_) => GenInfo {
            num,
            created_at: read_created_at(&meta_path),
            action: "apply".into(),
            changes: 0,
            resource_count: 0,
        },
    }
}

/// Count resources in lock files within a generation snapshot.
pub(super) fn count_lock_resources(gen_path: &Path) -> usize {
    let mut count = 0;
    if let Ok(entries) = std::fs::read_dir(gen_path) {
        for entry in entries.flatten() {
            let lock_path = entry.path().join("state.lock.yaml");
            if let Ok(content) = std::fs::read_to_string(&lock_path) {
                if let Ok(lock) = serde_yaml_ng::from_str::<crate::core::types::StateLock>(&content)
                {
                    count += lock.resources.len();
                }
            }
        }
    }
    count
}

/// Read created_at from a .generation.yaml metadata file.
pub(super) fn read_created_at(meta_path: &Path) -> String {
    std::fs::read_to_string(meta_path)
        .ok()
        .and_then(|c| {
            c.lines().find(|l| l.starts_with("created_at:")).map(|l| {
                l.trim_start_matches("created_at:")
                    .trim()
                    .trim_matches('"')
                    .to_string()
            })
        })
        .unwrap_or_else(|| "unknown".to_string())
}

/// Print generations as JSON.
fn print_generations_json(
    gens: &[(u32, String)],
    current: Option<u32>,
    gen_dir: &Path,
) -> Result<(), String> {
    let items: Vec<serde_json::Value> = gens
        .iter()
        .map(|(n, _)| {
            let info = read_gen_info(gen_dir, *n);
            serde_json::json!({
                "generation": n,
                "created_at": info.created_at,
                "current": current == Some(*n),
                "action": info.action,
                "changes": info.changes,
                "resources": info.resource_count,
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&items).map_err(|e| format!("JSON error: {e}"))?
    );
    Ok(())
}

/// FJ-2003: Diff two generations by number.
pub(crate) fn cmd_generation_diff(
    state_dir: &Path,
    from: u32,
    to: u32,
    json: bool,
) -> Result<(), String> {
    use crate::core::types::{diff_resource_sets, GenerationDiff};
    let gen_dir = generations_dir(state_dir);
    let from_dir = gen_dir.join(from.to_string());
    let to_dir = gen_dir.join(to.to_string());
    if !from_dir.exists() {
        return Err(format!("generation {from} not found"));
    }
    if !to_dir.exists() {
        return Err(format!("generation {to} not found"));
    }

    let from_locks = load_gen_locks(&from_dir);
    let to_locks = load_gen_locks(&to_dir);
    let all_machines: std::collections::BTreeSet<&str> = from_locks
        .keys()
        .map(|s| s.as_str())
        .chain(to_locks.keys().map(|s| s.as_str()))
        .collect();

    let mut diffs = Vec::new();
    for machine in &all_machines {
        let from_res = lock_to_tuples(from_locks.get(*machine));
        let to_res = lock_to_tuples(to_locks.get(*machine));
        let from_refs: Vec<(&str, &str, &str)> = from_res
            .iter()
            .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
            .collect();
        let to_refs: Vec<(&str, &str, &str)> = to_res
            .iter()
            .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
            .collect();
        let resources = diff_resource_sets(&from_refs, &to_refs);
        diffs.push(GenerationDiff {
            gen_from: from,
            gen_to: to,
            machine: machine.to_string(),
            resources,
        });
    }

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&diffs).map_err(|e| format!("JSON error: {e}"))?
        );
    } else {
        for diff in &diffs {
            print!("{}", diff.format_summary());
        }
        if diffs.iter().all(|d| !d.has_changes()) {
            println!("No changes between generation {from} and {to}.");
        }
    }
    Ok(())
}

/// Load locks from a generation directory (all machines).
pub(super) fn load_gen_locks(
    gen_dir: &Path,
) -> std::collections::HashMap<String, crate::core::types::StateLock> {
    let mut locks = std::collections::HashMap::new();
    let Ok(entries) = std::fs::read_dir(gen_dir) else {
        return locks;
    };
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let lock_path = entry.path().join("state.lock.yaml");
        if let Ok(content) = std::fs::read_to_string(&lock_path) {
            if let Ok(lock) = serde_yaml_ng::from_str::<crate::core::types::StateLock>(&content) {
                locks.insert(name, lock);
            }
        }
    }
    locks
}

/// Convert a StateLock to (resource_id, resource_type, hash) tuples.
pub(super) fn lock_to_tuples(
    lock: Option<&crate::core::types::StateLock>,
) -> Vec<(String, String, String)> {
    let Some(lock) = lock else { return Vec::new() };
    lock.resources
        .iter()
        .map(|(id, rl)| (id.clone(), rl.resource_type.to_string(), rl.hash.clone()))
        .collect()
}

/// Print generations as enriched text table (FJ-2002).
fn print_generations_text(gens: &[(u32, String)], current: Option<u32>, gen_dir: &Path) {
    for (num, _) in gens {
        let info = read_gen_info(gen_dir, *num);
        let marker = if current == Some(*num) { " *" } else { "" };
        let delta = if info.changes > 0 {
            format!(
                " ({} changes, {} resources)",
                info.changes, info.resource_count
            )
        } else if info.resource_count > 0 {
            format!(" ({} resources)", info.resource_count)
        } else {
            String::new()
        };
        println!(
            "  gen {}{marker} [{}] ({}){delta}",
            info.num, info.action, info.created_at
        );
    }
}
