//! Destroy, rollback, and undo.

use super::apply::*;
use super::helpers::*;
use crate::core::{codegen, executor, resolver, types};
use crate::transport;
use std::path::Path;

/// Destroy a single resource on its machine. Returns true on success.
fn destroy_single_resource(
    resource_id: &str,
    resource: &types::Resource,
    machine: &types::Machine,
) -> bool {
    let mut destroy_resource = resource.clone();
    destroy_resource.state = Some("absent".to_string());

    let script = match codegen::apply_script(&destroy_resource) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("  SKIP {resource_id}: codegen error: {e}");
            return false;
        }
    };

    if machine.is_container_transport() {
        let _ = crate::transport::container::ensure_container(machine);
    }

    match transport::exec_script(machine, &script) {
        Ok(out) if out.success() => {
            println!("  - {} ({})", resource_id, resource.resource_type);
            true
        }
        Ok(out) => {
            eprintln!(
                "  FAIL {}: exit {}: {}",
                resource_id,
                out.exit_code,
                out.stderr.trim()
            );
            false
        }
        Err(e) => {
            eprintln!("  FAIL {resource_id}: {e}");
            false
        }
    }
}

/// Clean up state lock files for the given machines.
fn cleanup_state_files(state_dir: &Path, machines: &[String], machine_filter: Option<&str>) {
    for machine_name in machines {
        if let Some(filter) = machine_filter {
            if machine_name != filter {
                continue;
            }
        }
        let lock_path = state_dir.join(machine_name).join("state.lock.yaml");
        if lock_path.exists() {
            let _ = std::fs::remove_file(&lock_path);
        }
        // forjar#449 (found by its falsifier): the BLAKE3 sidecar outlived the
        // lock, and the next `apply` refused — "lock file is missing but its
        // sidecar survives". A destroyed machine has no lock and no seal.
        let sidecar = state_dir.join(machine_name).join("state.lock.yaml.b3");
        if sidecar.exists() {
            let _ = std::fs::remove_file(&sidecar);
        }
    }
}

/// FJ-2005: Remove only succeeded resource entries from lock files on partial failure.
pub(crate) fn cleanup_succeeded_entries(
    state_dir: &Path,
    succeeded: &std::collections::HashMap<String, Vec<String>>,
) {
    for (machine_name, resource_ids) in succeeded {
        let lock_path = state_dir.join(machine_name).join("state.lock.yaml");
        let Ok(content) = std::fs::read_to_string(&lock_path) else {
            continue;
        };
        let Ok(mut lock) = serde_yaml_ng::from_str::<crate::core::types::StateLock>(&content)
        else {
            continue;
        };
        for rid in resource_ids {
            lock.resources.shift_remove(rid);
        }
        if lock.resources.is_empty() {
            let _ = std::fs::remove_file(&lock_path);
            let _ = std::fs::remove_file(state_dir.join(machine_name).join("state.lock.yaml.b3"));
        } else {
            // PMAT-565: through save_lock, never a bare serialise+write. It
            // stamps the writing binary into `generator`, keeps the creator in
            // `created_by`, writes atomically, and refreshes the BLAKE3 sidecar
            // forjar#449 needed here — one call instead of three chances to
            // forget one.
            let _ = crate::core::state::save_lock(state_dir, &lock);
        }
    }
}

/// #1337: the declared resource when it is secret-bearing (see
/// [`write_destroy_log_entry`]); `None` logs the resolved resource as before.
fn declared_if_secret<'a>(
    config: &'a types::ForjarConfig,
    resource_id: &str,
) -> Option<&'a types::Resource> {
    config
        .resources
        .get(resource_id)
        .filter(|raw| resolver::is_secret_bearing(raw, &config.params))
}

/// FJ-2005: Write a destroy log entry with pre-state for undo-destroy recovery.
///
/// #1337: `declared` is `Some(raw)` when the resource is secret-bearing. The
/// log then keeps the declaration as written (never the resolved secret) and
/// marks the entry not reliably recreatable: undo-destroy replays a fragment
/// without resolving it, so it cannot rebuild a value the log refused to keep.
pub(crate) fn write_destroy_log_entry(
    log_path: &Path,
    resource_id: &str,
    resource: &types::Resource,
    machine_name: &str,
    locks: &std::collections::HashMap<String, types::StateLock>,
    declared: Option<&types::Resource>,
) {
    let (logged, recreatable) = match declared {
        Some(raw) => (raw, false),
        None => (resource, resource.content.is_some()),
    };
    let pre_hash = locks
        .get(machine_name)
        .and_then(|l| l.resources.get(resource_id))
        .map(|rl| rl.hash.clone())
        .unwrap_or_default();

    let entry = types::DestroyLogEntry {
        timestamp: crate::tripwire::eventlog::now_iso8601(),
        machine: machine_name.to_string(),
        resource_id: resource_id.to_string(),
        resource_type: resource.resource_type.to_string(),
        pre_hash,
        generation: 0, // filled by caller if known
        config_fragment: serde_yaml_ng::to_string(logged).ok(),
        reliable_recreate: recreatable,
    };
    if let Ok(line) = entry.to_jsonl() {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
        {
            let _ = writeln!(f, "{line}");
        }
    }
}

/// Destroys one resource on one machine and logs it on success. Returns whether
/// the destroy succeeded; a machine missing from the config counts as a failure.
fn destroy_on_machine(
    config: &types::ForjarConfig,
    resource_id: &str,
    resource: &types::Resource,
    machine_name: &str,
    locks: &std::collections::HashMap<String, types::StateLock>,
    destroy_log_path: &Path,
) -> bool {
    let Some(machine) = config.machines.get(machine_name) else {
        eprintln!("  SKIP {resource_id}: machine '{machine_name}' not found");
        return false;
    };
    if !destroy_single_resource(resource_id, resource, machine) {
        return false;
    }
    // FJ-2005: Write pre-state to destroy-log.jsonl
    write_destroy_log_entry(
        destroy_log_path,
        resource_id,
        resource,
        machine_name,
        locks,
        declared_if_secret(config, resource_id),
    );
    true
}

/// Decides which machines a resource is destroyed on, narrowed by `-m`. A
/// `Multiple` target is destroyed on every one of its machines (the filter keeps
/// only the matching one); an empty list means skip this resource entirely,
/// either because the filter excludes it or it names no machine.
pub(super) fn destroy_target_machines<'a>(
    resource: &'a types::Resource,
    machine_filter: Option<&str>,
) -> Vec<&'a str> {
    let names: Vec<&str> = match &resource.machine {
        types::MachineTarget::Single(m) => vec![m.as_str()],
        types::MachineTarget::Multiple(ms) => ms.iter().map(String::as_str).collect(),
    };
    names
        .into_iter()
        .filter(|name| machine_filter.is_none_or(|filter| *name == filter))
        .collect()
}

pub(crate) fn cmd_destroy(
    file: &Path,
    state_dir: &Path,
    machine_filter: Option<&str>,
    yes: bool,
    verbose: bool,
) -> Result<(), String> {
    if !yes {
        return Err(
            "destroy requires --yes flag to confirm removal of all managed resources".to_string(),
        );
    }

    let config = parse_and_validate(file)?;
    // `build_execution_order` on the RAW config is sound: `depends_on` is
    // deliberately never templated (see resolver::tests_completeness).
    let execution_order = resolver::build_execution_order(&config)?;
    let reverse_order: Vec<String> = execution_order.into_iter().rev().collect();

    // FJ-2722 (PMAT-199): destroy MUST operate on resolved resources.
    //
    // It previously took resources straight from `config.resources` and handed
    // them to `codegen::apply_script` with `state: absent`. For a file resource
    // that generates `rm -rf '{{params.x}}/...'` — a destructive command against
    // a literal path, reported as a success, while the real resource survives
    // and its lock entry is removed. This is the third code path to make the
    // same mistake (drift in v1.11.0, the staleness probe in v1.11.1), which is
    // why `resolve_all` exists as the single entry point.
    let resolved = resolver::resolve_all(
        &config.resources,
        &config.params,
        &config.machines,
        &config.secrets,
    );

    if verbose {
        eprintln!(
            "Destroying {} resources in reverse order",
            reverse_order.len()
        );
    }

    let all_machines = executor::collect_machines(&config);
    // FJ-2005: Load locks to capture pre-hash for destroy log
    let locks = super::helpers_state::load_machine_locks(&config, state_dir, machine_filter)
        .unwrap_or_default();
    // forjar#1590 defect 1: what each machine holds BEFORE this run, across
    // every machine (not just `-m`'s), read before cleanup deletes the locks.
    let held_before = held_before_run(&config, state_dir);
    let destroy_log_path = state_dir.join("destroy-log.jsonl");
    let mut destroyed = 0u32;
    let mut failed = 0u32;
    let mut succeeded_resources: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();

    for resource_id in &reverse_order {
        let resource = match resolved.get(resource_id) {
            Some(r) => r,
            None => continue,
        };

        for machine_name in destroy_target_machines(resource, machine_filter) {
            let ok = destroy_on_machine(
                &config,
                resource_id,
                resource,
                machine_name,
                &locks,
                &destroy_log_path,
            );
            if ok {
                destroyed += 1;
                succeeded_resources
                    .entry(machine_name.to_string())
                    .or_default()
                    .push(resource_id.clone());
            } else {
                failed += 1;
            }
        }
    }

    if failed == 0 {
        // All succeeded — remove entire lock files
        cleanup_state_files(state_dir, &all_machines, machine_filter);
    } else {
        // FJ-2005: Partial failure — only remove lock entries for succeeded resources
        cleanup_succeeded_entries(state_dir, &succeeded_resources);
    }

    // forjar#449: record the generation this destroy produced, exactly as
    // apply does (GH-376: failures included — a generation is a record of what
    // happened). Without it `undo` had nothing earlier than "current" to
    // rewind to, and the destroy/undo roundtrip the contract
    // destroy-undo-roundtrip-v1 names could not happen.
    //
    // A generation pairs a state with the config that PRODUCED it, and `undo`
    // re-converges a generation by re-applying that config. The config that
    // produced a destroyed state is one that no longer declares what was
    // destroyed — recording the file's config unchanged would pair empty locks
    // with resources still declared, and a later `undo` landing here would
    // re-create everything the destroy removed (the quorum review's poisoned
    // rollback). So the recorded config drops exactly the resources this run
    // destroyed; a resource that failed to destroy, or was outside -m, stays.
    let produced = config_without(&config, &succeeded_resources, &held_before);
    super::apply_snapshot::maybe_record_generation(&produced, state_dir, false, verbose);

    println!();
    if failed > 0 {
        println!("Destroy completed with errors: {destroyed} destroyed, {failed} failed");
        return Err(format!("{failed} resource(s) failed to destroy"));
    }

    println!("Destroy complete: {destroyed} resources removed.");
    Ok(())
}

/// forjar#449: `config` with each destroyed resource narrowed to the machines
/// it still exists on, and dropped once it exists on none (see the generation
/// note in [`cmd_destroy`]). A generation must not declare a resource on a
/// machine this run destroyed it on, or `undo` to it re-creates it there.
pub(super) fn config_without(
    config: &types::ForjarConfig,
    destroyed: &std::collections::HashMap<String, Vec<String>>,
    held: &std::collections::HashMap<String, std::collections::HashSet<String>>,
) -> types::ForjarConfig {
    let mut produced = config.clone();
    for (id, res) in &config.resources {
        let targets = destroy_target_machines(res, None);
        let remaining = machines_remaining(id, res, destroyed, held);
        if remaining.is_empty() {
            produced.resources.shift_remove(id);
        } else if remaining.len() != targets.len() {
            if let Some(entry) = produced.resources.get_mut(id) {
                entry.machine = machine_target(remaining);
            }
        }
    }
    produced
}

/// The target naming exactly `machines`, which must not be empty.
pub(super) fn machine_target(mut machines: Vec<String>) -> types::MachineTarget {
    if machines.len() == 1 {
        return types::MachineTarget::Single(machines.remove(0));
    }
    types::MachineTarget::Multiple(machines)
}

/// The machines `id` still exists on after this run: every target whose lock
/// held `id` before this run and that this run did not destroy it on. A failed
/// destroy leaves the resource on its machine. A machine whose lock already
/// lacked `id` (an earlier run destroyed it there) does not hold it now.
fn machines_remaining(
    id: &str,
    res: &types::Resource,
    destroyed: &std::collections::HashMap<String, Vec<String>>,
    held: &std::collections::HashMap<String, std::collections::HashSet<String>>,
) -> Vec<String> {
    destroy_target_machines(res, None)
        .into_iter()
        .filter(|machine| held.get(*machine).is_some_and(|ids| ids.contains(id)))
        .filter(|machine| {
            !destroyed
                .get(*machine)
                .is_some_and(|ids| ids.iter().any(|d| d == id))
        })
        .map(str::to_string)
        .collect()
}

/// Which resource ids each configured machine's lock holds before this run,
/// across every machine (the `-m` filter does not apply: a machine outside it
/// still counts toward what the generation records). A missing lock means the
/// machine holds nothing. If any lock cannot be read, every machine a resource
/// targets is assumed to hold it: the pre-fix behaviour, so an unreadable lock
/// never drops a resource from the recorded config.
fn held_before_run(
    config: &types::ForjarConfig,
    state_dir: &Path,
) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    match super::helpers_state::load_machine_locks(config, state_dir, None) {
        Ok(locks) => locks
            .into_iter()
            .map(|(machine, lock)| (machine, lock.resources.keys().cloned().collect()))
            .collect(),
        Err(_) => {
            let mut assumed: std::collections::HashMap<String, std::collections::HashSet<String>> =
                std::collections::HashMap::new();
            for (id, res) in &config.resources {
                for machine in destroy_target_machines(res, None) {
                    assumed
                        .entry(machine.to_string())
                        .or_default()
                        .insert(id.clone());
                }
            }
            assumed
        }
    }
}

/// Rollback to a previous config revision from git history.
pub(crate) fn cmd_rollback(
    file: &Path,
    state_dir: &Path,
    revision: u32,
    machine_filter: Option<&str>,
    dry_run: bool,
    verbose: bool,
) -> Result<(), String> {
    let file_str = file.to_string_lossy();
    let git_ref = format!("HEAD~{revision}:{file_str}");
    let output = crate::core::gitenv::git()
        .args(["show", &git_ref])
        .output()
        .map_err(|e| format!("git show failed: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "cannot read {} from git history (HEAD~{}): {}",
            file_str,
            revision,
            stderr.trim()
        ));
    }

    let previous_yaml = String::from_utf8_lossy(&output.stdout);
    let previous_config: types::ForjarConfig = serde_yaml_ng::from_str(&previous_yaml)
        .map_err(|e| format!("cannot parse previous config (HEAD~{revision}): {e}"))?;
    let current_config = parse_and_validate(file)?;

    let changes = compute_rollback_changes(&previous_config, &current_config, revision);

    if changes.is_empty() {
        println!("No config changes between HEAD and HEAD~{revision}. Nothing to rollback.");
        return Ok(());
    }

    println!("Rollback to HEAD~{} ({}):", revision, previous_config.name);
    for c in &changes {
        println!("{c}");
    }
    println!();

    if dry_run {
        println!("Dry run: {} change(s) would be applied.", changes.len());
        return Ok(());
    }

    let temp_config = std::env::temp_dir().join("forjar-rollback.yaml");
    std::fs::write(&temp_config, previous_yaml.as_bytes())
        .map_err(|e| format!("cannot write temp config: {e}"))?;

    println!("Applying previous config with --force...");
    cmd_apply(
        &temp_config,
        state_dir,
        machine_filter,
        None,
        None,
        None,
        true,
        false,
        false,
        &[],
        false,
        None,
        false,
        verbose,
        None,
        None,
        false,
        false,
        None,
        false,
        false,
        0,
        true,
        false,
        None,
        false,
        None,
        None,
        None,
        false,
        None,
        false,
        None,  // telemetry_endpoint
        false, // refresh
        None,  // force_tag
        &[],
    )
}

/// Compare previous and current configs to find rollback changes.
pub(crate) fn compute_rollback_changes(
    previous: &types::ForjarConfig,
    current: &types::ForjarConfig,
    revision: u32,
) -> Vec<String> {
    let mut changes = Vec::new();
    for (id, prev_resource) in &previous.resources {
        if let Some(cur_resource) = current.resources.get(id) {
            let prev_yaml = serde_yaml_ng::to_string(prev_resource).unwrap_or_default();
            let cur_yaml = serde_yaml_ng::to_string(cur_resource).unwrap_or_default();
            if prev_yaml != cur_yaml {
                changes.push(format!("  ~ {id} (modified)"));
            }
        } else {
            changes.push(format!("  + {id} (will be re-added from HEAD~{revision})"));
        }
    }
    for id in current.resources.keys() {
        if !previous.resources.contains_key(id) {
            changes.push(format!(
                "  - {id} (exists now but not in HEAD~{revision}, will remain)"
            ));
        }
    }
    changes
}
