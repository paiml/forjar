//! GH-214: selector scope for `plan`.
//!
//! A selector must apply to EVERY part of a response. `machine_filter` was handed
//! to `print_plan` only, so the text summary and `--json` were computed from the
//! UNFILTERED plan:
//!
//! ```text
//!   $ forjar plan -m ghost          # a machine that does not exist
//!   Plan: 2 to add, ...             # empty body, count of 2
//!   $ forjar plan -m ghost --json
//!   to_create = 2
//! ```
//!
//! — one response contradicting itself. Filtering the plan itself makes body,
//! summary and JSON agree by construction rather than by three call sites each
//! remembering to.

use crate::core::resolver;
use crate::core::types::{ExecutionPlan, ForjarConfig, PlanAction};

/// Recompute the action counters from whatever survived a filter.
///
/// The summary line and `--json` read these PRECOMPUTED fields, not
/// `plan.changes.len()`, so a filter that retains the vector alone leaves
/// "2 to add" sitting next to an empty body.
fn recount(plan: &mut ExecutionPlan) {
    plan.to_create = 0;
    plan.to_update = 0;
    plan.to_destroy = 0;
    plan.unchanged = 0;
    for c in &plan.changes {
        match c.action {
            PlanAction::Create => plan.to_create += 1,
            PlanAction::Update => plan.to_update += 1,
            PlanAction::Destroy => plan.to_destroy += 1,
            PlanAction::NoOp => plan.unchanged += 1,
        }
    }
}

/// GH-214: `plan -r <RESOURCE>` — "Target specific resource".
///
/// Shipped as `Warning: --resource filter is not yet implemented for plan.
/// Flag ignored.` followed by the WHOLE plan, while `apply -r` on the same
/// config filtered correctly. Filtering the plan (rather than the config) keeps
/// the dependency order intact and makes body, summary and `--json` agree by
/// construction.
///
/// A selector that matches nothing is an error, following the same house rule
/// as the apply scope selectors: `plan -r a-fil` must not print an empty,
/// successful plan for `a-file`.
#[cfg(test)]
pub(crate) fn apply_resource_filter(
    plan: &mut ExecutionPlan,
    config: &ForjarConfig,
    resource_filter: Option<&str>,
) -> Result<(), String> {
    apply_selection_filter(plan, config, resource_filter, None, None)
}

/// GH-214: `plan -g <GROUP>` (FJ-281) — "Filter to resources in this group".
///
/// Matches the executor's own group predicate (`resource.resource_group`), so
/// `plan -g x` and `apply -g x` select the same set.
#[cfg(test)]
pub(crate) fn apply_group_filter(
    plan: &mut ExecutionPlan,
    config: &ForjarConfig,
    group_filter: Option<&str>,
) -> Result<(), String> {
    apply_selection_filter(plan, config, None, group_filter, None)
}

/// forjar#615: `-r` and `-g` select a resource set AND ITS `depends_on` CLOSURE.
///
/// `apply -r x` resolves its selection once (`apply_selection::resolve_selection`,
/// PMAT-160): the resources the positive selectors match, closed over
/// `depends_on`, so a targeted apply never executes against a prerequisite
/// that was never converged. `plan -r x` kept the exact id only. The two
/// commands computed different sets, and the plan an operator gated on did not
/// describe the apply. Measured on paiml/infra's lambda-labs, forjar 1.32.0:
/// `plan -r ollama-model-qwen35-4b` said "1 to add", and `apply -r` of the
/// same resource prompted "Apply 2 change(s) (2 create)"; the second was
/// `ollama-binary`, whose command removes `/usr/local/lib/ollama` and restarts
/// the shared daemon.
///
/// So the plan uses the resolver's rule: the positive set is the resources
/// matching EVERY supplied selector, and the kept set is its
/// `resolver::goal_closure`, the same function the apply resolver calls.
pub(crate) fn apply_selection_filter(
    plan: &mut ExecutionPlan,
    config: &ForjarConfig,
    resource: Option<&str>,
    group: Option<&str>,
    tag: Option<&str>,
) -> Result<(), String> {
    if resource.is_none() && group.is_none() && tag.is_none() {
        return Ok(());
    }
    // The same existence checks, with the same messages, `apply` runs.
    super::apply_selection::reject_empty_selection(config, resource, tag, group)?;
    // PMAT-890: `-t` is a positive selector like `-r` and `-g`; `apply -t`
    // closes it over `depends_on`, so `plan -t` must too.
    let has_tag =
        |r: &crate::core::types::Resource| tag.is_none_or(|t| r.tags.iter().any(|x| x == t));
    let in_group = |r: &crate::core::types::Resource| {
        group.is_none_or(|g| r.resource_group.as_deref() == Some(g))
    };
    let positive: Vec<String> = config
        .resources
        .iter()
        .filter(|(id, r)| {
            resource.is_none_or(|want| want == id.as_str()) && in_group(r) && has_tag(r)
        })
        .map(|(id, _)| id.clone())
        .collect();
    if positive.is_empty() {
        return Err(format!(
            "no resources match the selectors: --resource '{}', --group '{}', --tag '{}'",
            resource.unwrap_or_default(),
            group.unwrap_or_default(),
            tag.unwrap_or_default()
        ));
    }
    let keep = resolver::goal_closure(config, &positive)?;
    plan.changes.retain(|c| keep.contains(&c.resource_id));
    plan.execution_order.retain(|r| keep.contains(r));
    recount(plan);
    Ok(())
}

/// Restrict a plan to one machine, keeping every part of it consistent.
///
/// The summary line and `--json` read PRECOMPUTED counters, not
/// `plan.changes.len()`, so retaining the vector alone leaves "2 to add" sitting
/// next to an empty body. The counters are recomputed from what survives.
pub(crate) fn apply_machine_filter(plan: &mut ExecutionPlan, machine_filter: Option<&str>) {
    let Some(m) = machine_filter else { return };
    plan.changes.retain(|c| c.machine == m);
    plan.unprobed.retain(|u| u.machine == m);
    let keep: std::collections::HashSet<&str> = plan
        .changes
        .iter()
        .map(|c| c.resource_id.as_str())
        .chain(plan.unprobed.iter().map(|u| u.resource_id.as_str()))
        .collect();
    plan.execution_order.retain(|r| keep.contains(r.as_str()));
    recount(plan);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::{PlannedChange, ResourceType};

    fn change(id: &str, machine: &str, action: PlanAction) -> PlannedChange {
        PlannedChange {
            resource_id: id.to_string(),
            machine: machine.to_string(),
            resource_type: ResourceType::File,
            action,
            description: String::new(),
        }
    }

    fn plan_of(changes: Vec<PlannedChange>) -> ExecutionPlan {
        ExecutionPlan {
            name: "sel".into(),
            changes,
            execution_order: Vec::new(),
            to_create: 9,
            to_update: 9,
            to_destroy: 9,
            unchanged: 9,
            unprobed: Vec::new(),
        }
    }

    fn counts(p: &ExecutionPlan) -> (u32, u32, u32, u32) {
        (p.to_create, p.to_update, p.to_destroy, p.unchanged)
    }

    fn ids(p: &ExecutionPlan) -> Vec<&str> {
        p.changes.iter().map(|c| c.resource_id.as_str()).collect()
    }

    /// Every action kind on `local`, one Create on `other`. The counters start
    /// at 9, as stale pre-filter values, so a reset that never runs shows.
    fn mixed_plan() -> ExecutionPlan {
        plan_of(vec![
            change("a", "local", PlanAction::Create),
            change("b", "local", PlanAction::Update),
            change("c", "local", PlanAction::Destroy),
            change("d", "local", PlanAction::NoOp),
            change("e", "other", PlanAction::Create),
        ])
    }

    #[test]
    fn none_leaves_the_plan_and_its_counters_alone() {
        let mut p = mixed_plan();
        apply_machine_filter(&mut p, None);
        assert_eq!(ids(&p), ["a", "b", "c", "d", "e"]);
        assert_eq!(counts(&p), (9, 9, 9, 9));
    }

    #[test]
    fn keeps_only_the_named_machine_and_recounts_each_action() {
        let mut p = mixed_plan();
        apply_machine_filter(&mut p, Some("local"));
        assert_eq!(ids(&p), ["a", "b", "c", "d"]);
        assert_eq!(counts(&p), (1, 1, 1, 1));
    }

    #[test]
    fn the_other_machine_gets_its_own_counts() {
        let mut p = mixed_plan();
        apply_machine_filter(&mut p, Some("other"));
        assert_eq!(ids(&p), ["e"]);
        assert_eq!(counts(&p), (1, 0, 0, 0));
    }

    #[test]
    fn a_machine_with_only_noops_counts_only_unchanged() {
        let mut p = plan_of(vec![
            change("n1", "m", PlanAction::NoOp),
            change("n2", "m", PlanAction::NoOp),
            change("x", "z", PlanAction::Destroy),
        ]);
        apply_machine_filter(&mut p, Some("m"));
        assert_eq!(ids(&p), ["n1", "n2"]);
        assert_eq!(counts(&p), (0, 0, 0, 2));
    }

    #[test]
    fn machine_match_is_exact_not_a_prefix_or_superstring() {
        let mut p = plan_of(vec![
            change("a", "local", PlanAction::Create),
            change("b", "locals", PlanAction::Create),
            change("c", "loca", PlanAction::Create),
        ]);
        apply_machine_filter(&mut p, Some("local"));
        assert_eq!(ids(&p), ["a"]);
        assert_eq!(counts(&p), (1, 0, 0, 0));
    }

    #[test]
    fn unknown_machine_empties_the_plan_and_zeroes_every_counter() {
        let mut p = mixed_plan();
        p.execution_order = vec!["a".into(), "b".into(), "e".into()];
        p.unprobed = vec![crate::core::types::UnprobedResource {
            resource_id: "u1".into(),
            machine: "local".into(),
            reason: "unreachable".into(),
        }];
        apply_machine_filter(&mut p, Some("ghost"));
        assert!(p.changes.is_empty());
        assert!(p.execution_order.is_empty());
        assert!(p.unprobed.is_empty());
        assert_eq!(counts(&p), (0, 0, 0, 0));
    }

    #[test]
    fn keeps_only_matching_machine_in_execution_order_and_unprobed() {
        let mut p = mixed_plan();
        p.execution_order = vec!["e".into(), "b".into(), "a".into(), "d".into(), "c".into()];
        p.unprobed = vec![
            crate::core::types::UnprobedResource {
                resource_id: "u-local".into(),
                machine: "local".into(),
                reason: "offline".into(),
            },
            crate::core::types::UnprobedResource {
                resource_id: "u-other".into(),
                machine: "other".into(),
                reason: "offline".into(),
            },
        ];
        apply_machine_filter(&mut p, None);
        assert_eq!(p.execution_order, ["e", "b", "a", "d", "c"]);
        assert_eq!(p.unprobed.len(), 2);

        apply_machine_filter(&mut p, Some("local"));
        assert_eq!(p.execution_order, ["b", "a", "d", "c"]);
        assert_eq!(p.unprobed.len(), 1);
        assert_eq!(p.unprobed[0].resource_id, "u-local");
    }

    #[test]
    fn retains_shared_multi_machine_and_unprobed_only_resources_in_order() {
        let mut p = plan_of(vec![
            change("shared", "local", PlanAction::Create),
            change("shared", "other", PlanAction::Update),
            change("only-other", "other", PlanAction::Create),
        ]);
        p.unprobed = vec![
            crate::core::types::UnprobedResource {
                resource_id: "unprobed-local".into(),
                machine: "local".into(),
                reason: "offline".into(),
            },
            crate::core::types::UnprobedResource {
                resource_id: "unprobed-other".into(),
                machine: "other".into(),
                reason: "offline".into(),
            },
        ];
        p.execution_order = vec![
            "only-other".into(),
            "shared".into(),
            "unprobed-other".into(),
            "unprobed-local".into(),
        ];

        apply_machine_filter(&mut p, Some("local"));
        assert_eq!(ids(&p), ["shared"]);
        assert_eq!(p.execution_order, ["shared", "unprobed-local"]);
        assert_eq!(p.unprobed.len(), 1);
        assert_eq!(p.unprobed[0].resource_id, "unprobed-local");
        assert_eq!(counts(&p), (1, 0, 0, 0));
    }
}
