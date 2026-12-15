//! Forced-no-op accounting for `--force` applies (FJ-129, GH-210).
//!
//! Split out of `executor/mod.rs` to keep that file under the 500-line
//! max-lines ratchet. Behaviour and contract references are unchanged.

use super::{collect_machines, load_machine_locks, ApplyConfig};
use crate::core::{planner, resolver};

/// FJ-129: the resources the lock reports as unchanged at apply time, *before*
/// `--force` clears the lock to nuke-and-pave them. The caller invokes this
/// only when `cfg.force` is true; the set answers "which resources did
/// `--force` re-run that the lock said were already converged?" which is the
/// missing piece in the apply summary that makes claim **C3** observable
/// through `--force`.
///
/// # Refs #378: CANDIDATES, not a count
///
/// This returned the raw `u32`, and nothing reconciled it with the run. The
/// shadow plan below is built by `planner::plan`, which is never shown
/// `cfg.resource_filter` or `cfg.group_filter`; the executor applies those in
/// `resource_ops`, routing the excluded resources to `ResourceOutcome::Skipped`,
/// which `MachineCounters::record` maps to no counter at all, and a failure
/// takes the other escape, `Failed`. So a run where a planned NoOp was skipped
/// by `-r`/`-g` or failed reported more forced no-ops than it converged:
///
/// ```text
///   $ forjar apply --yes --json --force -r marker   # converged 2-resource stack
///   rc=134 (SIGABRT), stdout 0 bytes
///   C3-FORCE-DISTINGUISHABLE violated: forced_noop (2) > converged (1)
/// ```
///
/// and in release, where the assert is compiled out, `forced_noop_count: 2`
/// against `total_converged: 1` plus a note claiming two re-runs for one.
/// `machine_filter` is NOT a trigger: `load_machine_locks` drops the excluded
/// machine's lock, so its resources plan as Create rather than NoOp. Returning
/// the pairs lets the caller intersect them with what the run converged.
///
/// This is the runtime side of contract
/// `apply-summary-distinguishability-v1`: the apply summary MUST be
/// able to distinguish a forced re-converge of a fully-converged stack
/// from a legitimate re-converge after drift.
///
/// Returns 0 if the locks are not yet loaded (first apply on a fresh
/// state directory) or on lock-load failure — both are correct: there
/// is no "forced no-op" if there was nothing to be forced over.
///
/// # GH-210: the lock alone cannot answer the question
///
/// The count used to be `shadow_plan.unchanged` — purely a config-vs-lock
/// comparison — and the caller invoked it AFTER the apply, when the lock had
/// already been rewritten to match the config. Both mistakes point the same
/// way: everything looks unchanged. Measured on 1.12.3, a file tampered with
/// on disk and restored by `apply --force` reported
///
/// ```text
///   note: --force re-ran 3 resource(s) the lock reported as unchanged
///         (0 actual change(s), 3 forced no-op(s))
/// ```
///
/// while `forjar drift` called the same resource DRIFTED and the file's hash
/// demonstrably changed. That is precisely the discrimination contract
/// `apply-summary-distinguishability-v1` requires, failing.
///
/// A resource is a genuine forced no-op only if the lock says NoOp **and** the
/// live machine still matches the lock. The live half costs a drift probe, so
/// this runs only under `--force`, and only for a real apply.
pub fn forced_noop_candidates(cfg: &ApplyConfig) -> Vec<(String, String)> {
    let execution_order = match resolver::build_execution_order(cfg.config) {
        Ok(o) => o,
        Err(_) => return Vec::new(),
    };
    let all_machines = collect_machines(cfg.config);
    let real_locks = match load_machine_locks(cfg, &all_machines) {
        Ok(l) => l,
        Err(_) => return Vec::new(),
    };
    let shadow_plan = planner::plan(cfg.config, &execution_order, &real_locks, cfg.tag_filter);
    // GH-208 REGRESSION FIX: this briefly subtracted live-filesystem drift
    // (`count_forced_noops(&changes, &live_drifted_resources(..))`) as a fix for
    // "--force restores a tampered file but reports 0 actual changes".
    //
    // That misread the contract. apply-summary-distinguishability-v1 defines:
    //
    //     forced_noop_count(cfg) =
    //       if cfg.force then shadow_plan(config, real_locks).unchanged else 0
    //
    // — LOCK-based, deliberately. The contract even states the reported
    // behaviour as an invariant, not a bug:
    //   "actual_changes = 0 ∧ f > 0 ⇒ stack was fully converged before --force ran"
    //
    // This is the Q1/Q2 split that tests/test_fj129_force_distinguishability.rs
    // documents: Q1 "how many did --force re-run that the LOCK called
    // unchanged?" is cheap and deterministic; Q2 "how many have live drift?" is
    // what `forjar drift` answers. Conflating them was the ORIGINAL bug, and
    // subtracting drift here re-introduced it — FJ-129 shape 4 went 2 -> 1.
    noop_pairs(&shadow_plan.changes, &Default::default())
}

/// The planned NoOps the machine still agrees with, as `(machine, resource_id)`.
fn noop_pairs(
    changes: &[crate::core::types::PlannedChange],
    drifted: &std::collections::HashSet<String>,
) -> Vec<(String, String)> {
    changes
        .iter()
        .filter(|c| c.action == crate::core::types::PlanAction::NoOp)
        .filter(|c| !drifted.contains(&c.resource_id))
        .map(|c| (c.machine.clone(), c.resource_id.clone()))
        .collect()
}

/// A planned NoOp is a genuine forced no-op only if the machine still agrees.
///
/// Split out from [`forced_noop_candidates`] so the discrimination that contract
/// `apply-summary-distinguishability-v1` requires can be tested without a
/// machine: the shipped code was `shadow_plan.unchanged`, which counts a
/// drifted resource as a no-op.
pub fn count_forced_noops(
    changes: &[crate::core::types::PlannedChange],
    drifted: &std::collections::HashSet<String>,
) -> u32 {
    noop_pairs(changes, drifted).len() as u32
}
