//! forjar#497: the planner's census of what it did not measure.
//!
//! `determine_present_action` lets an observed probe override a matching
//! config hash, and falls through to the hash comparison when there is no
//! probe. So a MISSING probe and a probe that found nothing stale produce the
//! same `NoOp`, and the probe is only taken for machines this host answers
//! for — every SSH target, and since forjar#495 every pepita namespace, has
//! planned `NoOp` over changed sources for as long as the probe has existed.
//!
//! The action is left alone on purpose. Planning `Update` for every resource
//! this host cannot probe would rebuild every remote task on every apply and
//! break f(f(x)) = f(x) at the plan level. What changes is that the plan says
//! which resources it could not measure, in the shape `drift` already uses
//! for a resource it could not evaluate: named, with a reason, never counted
//! as clean by omission. This is the repository's own doctrine — an
//! UNMEASURED check must never print the same thing as a passed one.
//!
//! The census is a pure post-pass over the finished change set. It reads the
//! config, the changes and the probe map the planner was handed, and nothing
//! else: no filesystem, no transport.

use crate::core::task::{declares_inputs, probe_covers, ProbeMap};
use crate::core::types::{ForjarConfig, PlanAction, PlannedChange, Resource, UnprobedResource};

/// Name every converged resource whose declared build I/O this plan did not
/// measure, per (resource, machine).
///
/// `NoOp` only. A resource that plans `Create` or `Update` is going to run,
/// so a missing probe hides nothing behind it; listing it would be the
/// unconditional banner the forjar#342 contract forbids, and noise is how a
/// disclosure stops being read. A resource that declares no `task_inputs`,
/// `ambient_inputs` or `output_artifacts` had nothing to probe and is never
/// named.
///
/// Called AFTER `propagation`, so a `NoOp` that a rebuilt prerequisite just
/// promoted to `Update` is no longer counted as silence.
pub(super) fn census(
    config: &ForjarConfig,
    changes: &[PlannedChange],
    probes: &ProbeMap,
) -> Vec<UnprobedResource> {
    changes
        .iter()
        .filter(|c| c.action == PlanAction::NoOp)
        .filter_map(|c| {
            let resource = config.resources.get(&c.resource_id)?;
            if !declares_build_io(resource) {
                return None;
            }
            let reason = unprobed_reason(config, &c.resource_id, &c.machine, probes)?;
            Some(UnprobedResource {
                resource_id: c.resource_id.clone(),
                machine: c.machine.clone(),
                reason,
            })
        })
        .collect()
}

/// The resource declares something the probe would have measured.
fn declares_build_io(resource: &Resource) -> bool {
    declares_inputs(resource) || !resource.output_artifacts.is_empty()
}

/// Why no probe stands behind this (resource, machine), or `None` when one
/// does.
///
/// The map decides, alone. It is keyed by (machine, resource) since
/// forjar#499, so an entry is a digest of THAT machine's tree and nothing
/// else. `probe_covers` (one definition, shared with the probe) only words
/// the reason: a machine this host does not answer for was skipped on
/// purpose; a machine it does answer for with no entry is a probe the caller
/// could have taken and did not — an older caller passing an empty map, or a
/// digest that came back empty and was dropped.
fn unprobed_reason(
    config: &ForjarConfig,
    resource_id: &str,
    machine: &str,
    probes: &ProbeMap,
) -> Option<String> {
    if probes.get(machine, resource_id).is_some() {
        return None;
    }
    if probe_covers(config, machine) {
        return Some(format!("no probe was taken for {resource_id} on {machine}"));
    }
    Some(format!(
        "this host does not answer for machine {machine}, so the declared \
         inputs and artifacts of {resource_id} were not measured"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A task resource built from the YAML fields it declares.
    fn task(fields: &str) -> Resource {
        serde_yaml_ng::from_str(&format!("type: task\ncommand: \"true\"\n{fields}"))
            .expect("fixture resource")
    }

    #[test]
    fn a_declared_file_input_alone_is_build_io() {
        assert!(declares_build_io(&task("task_inputs: [src.txt]\n")));
    }

    #[test]
    fn a_declared_ambient_input_alone_is_build_io() {
        assert!(declares_build_io(&task("ambient_inputs: [\"echo v1\"]\n")));
    }

    #[test]
    fn a_declared_artifact_alone_is_build_io() {
        assert!(declares_build_io(&task("output_artifacts: [out.txt]\n")));
    }

    #[test]
    fn two_artifacts_alone_are_build_io() {
        assert!(declares_build_io(&task(
            "output_artifacts: [a.txt, b.txt]\n"
        )));
    }

    #[test]
    fn nothing_declared_is_not_build_io() {
        assert!(!declares_build_io(&task("")));
    }

    #[test]
    fn the_artifact_boundary_is_zero_versus_one() {
        assert!(!declares_build_io(&task("output_artifacts: []\n")));
        assert!(declares_build_io(&task("output_artifacts: [out.txt]\n")));
    }
}
