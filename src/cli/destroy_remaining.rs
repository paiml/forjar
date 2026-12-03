//! Which resources a destroy still leaves on which machines: the generation
//! a destroy records (forjar#449, forjar#1590 defect 1).

use super::destroy::destroy_target_machines;
use crate::core::{state, types};
use std::path::Path;

/// forjar#449: `config` with each destroyed resource narrowed to the machines
/// it still exists on, and dropped once it exists on none (see the generation
/// note in [`cmd_destroy`](super::destroy::cmd_destroy)). A generation must not
/// declare a resource on a machine this run destroyed it on, or `undo` to it
/// re-creates it there. `machine_filter` is the `-m` filter: the machines this
/// run tried are the ones it passes.
pub(super) fn config_without(
    config: &types::ForjarConfig,
    destroyed: &std::collections::HashMap<String, Vec<String>>,
    held: &std::collections::HashMap<String, std::collections::HashSet<String>>,
    machine_filter: Option<&str>,
) -> types::ForjarConfig {
    let mut produced = config.clone();
    for (id, res) in &config.resources {
        let targets = destroy_target_machines(res, None);
        let remaining = machines_remaining(id, res, destroyed, held, machine_filter);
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

/// The machines `id` still exists on after this run. The rule:
/// 1. A machine this run tried (it passes the `-m` filter) keeps `id` when the
///    destroy there did not succeed, whatever its lock says; it loses `id` when
///    the destroy succeeded.
/// 2. A machine this run did not try (outside `-m`) keeps `id` only when its
///    lock was read and holds it. A lock that lacks `id`, or no lock file at
///    all (the state records nothing there), drops it. A lock that cannot be
///    read is assumed to hold it (see [`held_before_run`]), so it is kept.
fn machines_remaining(
    id: &str,
    res: &types::Resource,
    destroyed: &std::collections::HashMap<String, Vec<String>>,
    held: &std::collections::HashMap<String, std::collections::HashSet<String>>,
    machine_filter: Option<&str>,
) -> Vec<String> {
    let tried = destroy_target_machines(res, machine_filter);
    destroy_target_machines(res, None)
        .into_iter()
        .filter(|machine| {
            if tried.contains(machine) {
                !destroyed
                    .get(*machine)
                    .is_some_and(|ids| ids.iter().any(|d| d == id))
            } else {
                held.get(*machine).is_some_and(|ids| ids.contains(id))
            }
        })
        .map(str::to_string)
        .collect()
}

/// Which resource ids each targeted machine's lock holds before this run, across
/// every machine (the `-m` filter does not apply). A machine with no lock file
/// has no entry, which `machines_remaining` reads as holding nothing on a
/// machine this run did not try. If any lock cannot be read, every machine a
/// resource targets is assumed to hold it: the pre-fix behaviour, so an
/// unreadable lock never drops a resource from the recorded config.
pub(super) fn held_before_run(
    config: &types::ForjarConfig,
    state_dir: &Path,
) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    // Every machine a resource targets, declared or not: a resource may name an
    // undeclared localhost, and its lock still records what the run holds.
    let mut held = std::collections::HashMap::new();
    for machine in target_machines(config) {
        match state::load_lock(state_dir, &machine) {
            Ok(Some(lock)) => {
                held.insert(machine, lock.resources.keys().cloned().collect());
            }
            Ok(None) => {}
            Err(_) => return assume_all_held(config),
        }
    }
    held
}

/// Every machine name some resource targets, `-m` not applied.
fn target_machines(config: &types::ForjarConfig) -> std::collections::BTreeSet<String> {
    config
        .resources
        .values()
        .flat_map(|res| destroy_target_machines(res, None))
        .map(str::to_string)
        .collect()
}

/// Every resource on every machine it targets: the held map when a lock cannot
/// be read, the pre-fix behaviour.
fn assume_all_held(
    config: &types::ForjarConfig,
) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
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
