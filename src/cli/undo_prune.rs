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

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use crate::core::types::{ForjarConfig, StateLock};

/// What undo has to destroy: resource id to the machines it has to leave.
/// Sorted, so the staged config is deterministic.
pub(super) type Gone = BTreeMap<String, BTreeSet<String>>;

/// Every (resource, machine) pair held by a live lock but not by the target
/// generation's lock for that same machine (or whose machine has no lock at all
/// in the target). A resource absent on one machine says nothing about the
/// others it targets.
pub(super) fn absent_from_target(
    current_locks: &HashMap<String, StateLock>,
    target_locks: &HashMap<String, StateLock>,
) -> Gone {
    let mut gone = Gone::new();
    for (machine, cl) in current_locks {
        let tl = target_locks.get(machine);
        for rid in cl.resources.keys() {
            if tl.is_none_or(|t| !t.resources.contains_key(rid)) {
                gone.entry(rid.clone()).or_default().insert(machine.clone());
            }
        }
    }
    gone
}

/// The current config narrowed to `gone`: same machines, params and secrets,
/// only those resources, each targeting only the machines it has to leave, with
/// `depends_on` edges into dropped resources removed (the resolver rejects
/// dangling edges, and a kept resource is not destroyed).
///
/// A resource's targets are only ever narrowed, never widened: a lock entry on
/// a machine the current config no longer targets is not destroyed there.
///
/// `cmd_destroy` visits every machine a resource targets, so this narrowing is
/// what keeps undo off a machine where the target generation holds it.
pub(super) fn narrowed_config(current: &ForjarConfig, gone: &Gone) -> ForjarConfig {
    let mut cfg = current.clone();
    cfg.resources.retain(|id, r| {
        let Some(leaving) = gone.get(id) else {
            return false;
        };
        let targets: Vec<String> = super::destroy::destroy_target_machines(r, None)
            .into_iter()
            .filter(|m| leaving.contains(*m))
            .map(str::to_string)
            .collect();
        if targets.is_empty() {
            return false;
        }
        r.machine = super::destroy::machine_target(targets);
        true
    });
    let kept: BTreeSet<String> = cfg.resources.keys().cloned().collect();
    for r in cfg.resources.values_mut() {
        r.depends_on.retain(|d| kept.contains(d));
    }
    cfg
}

/// `id (machine, machine)` for each resource about to be destroyed.
fn describe(cfg: &ForjarConfig) -> Vec<String> {
    cfg.resources
        .iter()
        .map(|(id, r)| {
            let machines = super::destroy::destroy_target_machines(r, None);
            format!("{id} ({})", machines.join(", "))
        })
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

/// Destroy, on each machine, every resource its live lock holds that the target
/// generation does not hold there, using the current config's definitions. A
/// no-op when the target holds everything. Generation recording is paused: this
/// is half of an undo, not a new generation.
pub(super) fn destroy_absent_from_target(p: &UndoPrune<'_>) -> Result<(), String> {
    let gone = absent_from_target(p.current_locks, p.target_locks);
    let cfg = narrowed_config(p.current_config, &gone);
    if cfg.resources.is_empty() {
        return Ok(());
    }
    let body = serde_yaml_ng::to_string(&cfg)
        .map_err(|e| format!("cannot stage the resources to destroy: {e}"))?;
    // Staged under the CURRENT generation's number so it never collides with
    // the target generation's replay file, which is already staged.
    let staged = super::undo_replay::ReplayConfig::stage(p.file, p.current, &body)?;
    println!(
        "\nDestroying {} resource(s) the target generation does not hold: {}",
        cfg.resources.len(),
        describe(&cfg).join(", ")
    );
    let _paused = super::apply_snapshot::PauseGenerationRecording::new();
    super::destroy::cmd_destroy(staged.path(), p.state_dir, p.machine_filter, true, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::{MachineTarget, ResourceLock, ResourceStatus, ResourceType};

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

    fn pairs(entries: &[(&str, &[&str])]) -> Gone {
        entries
            .iter()
            .map(|(id, ms)| {
                let machines = ms.iter().map(|m| (*m).to_string()).collect();
                ((*id).to_string(), machines)
            })
            .collect()
    }

    fn config() -> ForjarConfig {
        serde_yaml_ng::from_str(concat!(
            "version: \"1.0\"\nname: x\n",
            "machines:\n",
            "  m: { hostname: h, addr: 127.0.0.1 }\n",
            "  n: { hostname: i, addr: 127.0.0.1 }\n",
            "resources:\n",
            "  a: { type: file, machine: m, path: /tmp/a }\n",
            "  b: { type: file, machine: [m, n], path: /tmp/b, depends_on: [a] }\n"
        ))
        .unwrap()
    }

    #[test]
    fn absent_is_the_live_minus_target_per_machine() {
        let cur = HashMap::from([
            ("m".to_string(), lock(&["a", "b"])),
            ("n".to_string(), lock(&["a", "c"])),
        ]);
        let tgt = HashMap::from([("m".to_string(), lock(&["a"]))]);
        // `a` stays on m, so only its copy on n is gone.
        assert_eq!(
            absent_from_target(&cur, &tgt),
            pairs(&[("a", &["n"]), ("b", &["m"]), ("c", &["n"])])
        );
        assert!(absent_from_target(&tgt, &cur).is_empty());
    }

    #[test]
    fn narrowed_config_targets_only_the_machines_a_resource_leaves() {
        let n = narrowed_config(&config(), &pairs(&[("b", &["n"])]));
        assert_eq!(n.resources.keys().collect::<Vec<_>>(), vec!["b"]);
        assert_eq!(n.resources["b"].machine, MachineTarget::Single("n".into()));
        assert!(n.resources["b"].depends_on.is_empty());
        assert_eq!(n.machines.len(), 2);
        assert_eq!(describe(&n), vec!["b (n)"]);
    }

    #[test]
    fn narrowed_config_never_widens_a_resource_to_an_untargeted_machine() {
        // A lock entry for `a` on n, which the current config does not target.
        let n = narrowed_config(&config(), &pairs(&[("a", &["n"]), ("b", &["m", "n"])]));
        assert_eq!(n.resources.keys().collect::<Vec<_>>(), vec!["b"]);
        assert!(
            n.resources["b"].depends_on.is_empty(),
            "edge into dropped a"
        );
        assert_eq!(describe(&n), vec!["b (m, n)"]);
    }

    #[test]
    fn absent_is_per_machine_when_machines_hold_disjoint_resources() {
        // Carried over from the #1572 test: `c` lives only on n, so it is gone there.
        let mut cur = HashMap::new();
        cur.insert("m".to_string(), lock(&["a", "b"]));
        cur.insert("n".to_string(), lock(&["c"]));
        let mut tgt = HashMap::new();
        tgt.insert("m".to_string(), lock(&["a"]));
        assert_eq!(
            absent_from_target(&cur, &tgt),
            pairs(&[("b", &["m"]), ("c", &["n"])])
        );
    }

    #[test]
    fn narrowed_config_keeps_only_gone_and_drops_edges_into_kept() {
        // Carried over from the #1572 test: a single-machine config.
        let yaml = concat!(
            "version: \"1.0\"\nname: x\n",
            "machines: { m: { hostname: h, addr: 127.0.0.1 } }\n",
            "resources:\n",
            "  a: { type: file, machine: m, path: /tmp/a }\n",
            "  b: { type: file, machine: m, path: /tmp/b, depends_on: [a] }\n"
        );
        let cfg: ForjarConfig = serde_yaml_ng::from_str(yaml).unwrap();
        let n = narrowed_config(&cfg, &pairs(&[("b", &["m"])]));
        assert_eq!(n.resources.keys().collect::<Vec<_>>(), vec!["b"]);
        assert!(n.resources["b"].depends_on.is_empty());
        assert_eq!(n.resources["b"].machine, MachineTarget::Single("m".into()));
    }

    #[test]
    fn narrowed_config_keeps_only_machines_where_resource_is_gone() {
        // Carried over from the #1572 test: a multi-machine resource gone on n only.
        let yaml = concat!(
            "version: \"1.0\"\nname: x\n",
            "machines:\n  m: { hostname: h, addr: 127.0.0.1 }\n  n: { hostname: h2, addr: 127.0.0.2 }\n",
            "resources:\n",
            "  a: { type: file, machine: [m, n], path: /tmp/a }\n"
        );
        let cfg: ForjarConfig = serde_yaml_ng::from_str(yaml).unwrap();
        let n = narrowed_config(&cfg, &pairs(&[("a", &["n"])]));
        assert_eq!(n.resources["a"].machine.to_vec(), vec!["n"]);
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
}
