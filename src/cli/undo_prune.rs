//! forjar#449: `undo` must DESTROY what the target generation does not hold.
//!
//! `compute_undo_diff` has always announced such resources as "will be
//! destroyed", but the replay that follows is an `apply`, and apply never
//! removes anything. So `apply a` → `apply a,b` → `undo` printed the promise
//! and left `b` on the host, and — the review's poisoned rollback — undo onto
//! the generation a `destroy` recorded left the destroyed resources standing.
//!
//! The destroy runs BEFORE `rollback_to_generation` because it needs the live
//! locks (pre-hash for the destroy log) and the CURRENT config's definitions of
//! the resources; the target generation, by construction, no longer declares
//! them.
//!
//! That ordering is why `cmd_undo` asks `refuse_multi_stack_restore` at its top
//! rather than relying on the copy inside `rollback_to_generation` (PMAT-161):
//! anything this module destroys is destroyed before the restore can refuse.
//! Any new refusal about the RESTORE belongs above this call, not below it.

use std::collections::HashMap;
use std::path::Path;

use crate::core::types::{ForjarConfig, StateLock};

/// `(machine, resource id)` pairs present in a live lock but absent from the
/// target generation's lock for that same machine (or whose machine has no
/// lock at all in the target). Sorted, so the staged config is deterministic.
pub(super) fn absent_pairs(
    current_locks: &HashMap<String, StateLock>,
    target_locks: &HashMap<String, StateLock>,
) -> Vec<(String, String)> {
    let mut gone: Vec<(String, String)> = current_locks
        .iter()
        .flat_map(|(machine, cl)| {
            let tl = target_locks.get(machine);
            cl.resources
                .keys()
                .filter(move |rid| tl.is_none_or(|t| !t.resources.contains_key(*rid)))
                .map(move |rid| (machine.clone(), rid.clone()))
        })
        .collect();
    gone.sort();
    gone.dedup();
    gone
}

/// Resource ids absent from the target on at least one machine. Sorted.
pub(super) fn absent_from_target(
    current_locks: &HashMap<String, StateLock>,
    target_locks: &HashMap<String, StateLock>,
) -> Vec<String> {
    let mut ids: Vec<String> = absent_pairs(current_locks, target_locks)
        .into_iter()
        .map(|(_, id)| id)
        .collect();
    ids.dedup();
    ids
}

/// The current config narrowed to the `gone` pairs: same machines, params and
/// secrets. Each kept resource's `machine` list narrows to the machines where
/// it is absent from the target, so destroy never touches a machine that still
/// holds it (#1467). `depends_on` edges to resources not kept are dropped (the
/// resolver rejects dangling edges, and a kept resource is not destroyed).
pub(super) fn narrowed_config(current: &ForjarConfig, gone: &[(String, String)]) -> ForjarConfig {
    let mut cfg = current.clone();
    cfg.resources.retain(|id, r| {
        let machines = gone_machines(gone, id, r);
        if machines.is_empty() {
            return false;
        }
        r.machine = crate::core::types::MachineTarget::Multiple(machines);
        true
    });
    let kept: std::collections::HashSet<String> = cfg.resources.keys().cloned().collect();
    for r in cfg.resources.values_mut() {
        r.depends_on.retain(|d| kept.contains(d));
    }
    cfg
}

/// The machines of `r` on which resource `id` is in `gone`, in `r`'s order.
fn gone_machines(
    gone: &[(String, String)],
    id: &str,
    r: &crate::core::types::Resource,
) -> Vec<String> {
    r.machine
        .to_vec()
        .into_iter()
        .filter(|m| gone.iter().any(|(gm, gi)| gm == m && gi == id))
        .collect()
}

/// What an undo needs in order to destroy: where the live config is, the
/// state dir, the current generation number (the staged file is named after
/// it), the current config and both lock sets, and the machine filter.
pub(super) struct UndoPrune<'a> {
    pub file: &'a Path,
    pub state_dir: &'a Path,
    pub current: u32,
    pub current_config: &'a ForjarConfig,
    pub current_locks: &'a HashMap<String, StateLock>,
    pub target_locks: &'a HashMap<String, StateLock>,
    pub machine_filter: Option<&'a str>,
}

/// Destroy every resource the live state holds that the target generation
/// does not, using the current config's definitions. A no-op when the target
/// holds everything. Generation recording is paused: this is half of an undo,
/// not a new generation.
pub(super) fn destroy_absent_from_target(p: &UndoPrune<'_>) -> Result<(), String> {
    let gone = absent_pairs(p.current_locks, p.target_locks);
    if gone.is_empty() {
        return Ok(());
    }
    let cfg = narrowed_config(p.current_config, &gone);
    let mut ids: Vec<String> = gone.iter().map(|(_, id)| id.clone()).collect();
    ids.sort();
    ids.dedup();
    let body = serde_yaml_ng::to_string(&cfg)
        .map_err(|e| format!("cannot stage the resources to destroy: {e}"))?;
    // Staged under the CURRENT generation's number so it never collides with
    // the target generation's replay file, which is already staged.
    let staged = super::undo_replay::ReplayConfig::stage(p.file, p.current, &body)?;
    println!(
        "\nDestroying {} resource(s) the target generation does not hold: {}",
        ids.len(),
        ids.join(", ")
    );
    let _paused = super::apply_snapshot::PauseGenerationRecording::new();
    super::destroy::cmd_destroy(staged.path(), p.state_dir, p.machine_filter, true, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::{ResourceLock, ResourceStatus, ResourceType};

    fn lock(ids: &[&str]) -> StateLock {
        let mut l = crate::core::state::new_lock("m", "h");
        for id in ids {
            l.resources.insert(
                (*id).to_string(),
                ResourceLock {
                    resource_type: ResourceType::File,
                    status: ResourceStatus::Unknown,
                    applied_at: None,
                    duration_seconds: None,
                    hash: String::new(),
                    observed: None,
                    details: std::collections::HashMap::new(),
                },
            );
        }
        l
    }

    #[test]
    fn absent_is_the_live_minus_target_per_machine() {
        let mut cur = HashMap::new();
        cur.insert("m".to_string(), lock(&["a", "b"]));
        cur.insert("n".to_string(), lock(&["c"]));
        let mut tgt = HashMap::new();
        tgt.insert("m".to_string(), lock(&["a"]));
        assert_eq!(absent_from_target(&cur, &tgt), vec!["b", "c"]);
        assert!(absent_from_target(&tgt, &cur).is_empty());
    }

    #[test]
    fn narrowed_config_keeps_only_gone_and_drops_edges_into_kept() {
        let yaml = concat!(
            "version: \"1.0\"\nname: x\n",
            "machines: { m: { hostname: h, addr: 127.0.0.1 } }\n",
            "resources:\n",
            "  a: { type: file, machine: m, path: /tmp/a }\n",
            "  b: { type: file, machine: m, path: /tmp/b, depends_on: [a] }\n"
        );
        let cfg: ForjarConfig = serde_yaml_ng::from_str(yaml).unwrap();
        let n = narrowed_config(&cfg, &[("m".to_string(), "b".to_string())]);
        assert_eq!(n.resources.keys().collect::<Vec<_>>(), vec!["b"]);
        assert!(n.resources["b"].depends_on.is_empty());
        assert_eq!(n.machines.len(), 1);
    }

    #[test]
    fn nothing_absent_is_a_noop_without_touching_the_host() {
        let cur = HashMap::from([("m".to_string(), lock(&["a"]))]);
        let cfg = ForjarConfig::default();
        let p = UndoPrune {
            file: Path::new("/nonexistent/forjar.yaml"),
            state_dir: Path::new("/nonexistent/state"),
            current: 1,
            current_config: &cfg,
            current_locks: &cur,
            target_locks: &cur,
            machine_filter: None,
        };
        assert_eq!(destroy_absent_from_target(&p), Ok(()));
    }

    #[test]
    fn narrowed_config_keeps_only_machines_where_resource_is_gone() {
        // #1467: `a` on [m, n]; the target holds it on m only. Undo must never
        // hand destroy `m`, so the staged `a` narrows to the literal list [n].
        let yaml = concat!(
            "version: \"1.0\"\nname: x\n",
            "machines: { m: { hostname: h, addr: 127.0.0.1 }, n: { hostname: h2, addr: 127.0.0.2 } }\n",
            "resources:\n",
            "  a: { type: file, machine: [m, n], path: /tmp/a }\n"
        );
        let cfg: ForjarConfig = serde_yaml_ng::from_str(yaml).unwrap();
        let n = narrowed_config(&cfg, &[("n".to_string(), "a".to_string())]);
        assert_eq!(n.resources["a"].machine.to_vec(), vec!["n".to_string()]);
    }

    #[test]
    fn absent_pairs_are_per_machine() {
        let cur = HashMap::from([
            ("m".to_string(), lock(&["a"])),
            ("n".to_string(), lock(&["a"])),
        ]);
        let tgt = HashMap::from([("m".to_string(), lock(&["a"]))]);
        assert_eq!(
            absent_pairs(&cur, &tgt),
            vec![("n".to_string(), "a".to_string())]
        );
    }
}
