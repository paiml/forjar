//! `forjar plan --json`.
//!
//! Split out of `plan.rs` (forjar#342): that file was 514 lines against the
//! repo's 500-line ceiling, which the pre-commit ratchet enforces by refusing
//! growth, so the disclosure this issue needed could not be added in place.

use crate::core::types;

/// One change as a JSON object, with the declared grouping when the resource has it.
fn change_entry(c: &types::PlannedChange, config: &types::ForjarConfig) -> serde_json::Value {
    let mut entry = serde_json::json!({
        "resource_id": c.resource_id,
        "machine": c.machine,
        "resource_type": c.resource_type,
        "action": c.action,
        "description": c.description,
    });
    if let Some(res) = config.resources.get(&c.resource_id) {
        if let Some(ref rg) = res.resource_group {
            entry["resource_group"] = serde_json::json!(rg);
        }
        if !res.tags.is_empty() {
            entry["tags"] = serde_json::json!(res.tags);
        }
        if !res.depends_on.is_empty() {
            entry["depends_on"] = serde_json::json!(res.depends_on);
        }
    }
    entry
}

fn disclosure_for(
    plan: &types::ExecutionPlan,
    unconsulted: usize,
    refreshed: Option<&super::plan_refresh::RefreshOutcome>,
) -> Option<String> {
    match refreshed {
        Some(r) => super::print_helpers::fold_plan_disclosure(
            super::plan_refresh::refreshed_scope_disclosure(r),
            &plan.unprobed,
        ),
        None => super::print_helpers::plan_disclosure(unconsulted, &plan.unprobed),
    }
}

/// FJ-301: Serialize plan as enriched JSON with resource metadata.
///
/// forjar#342 landed the scope disclosure on the TTY rendering only, because
/// `print_scope_disclosure` formatted the sentence and immediately printed it —
/// there was no value for this function to serialise. That inverted the issue's
/// own threat model: the consumers that cannot notice a missing disclosure (a
/// CI parser, an MCP agent reading `to_update: 0`) were the ones still receiving
/// an undisclosed lock diff, while the human at a terminal, who at least has
/// `forjar drift` in muscle memory, was the only one told.
///
/// forjar#497 adds the THIRD blind spot in the same shape: `unprobed`, the
/// converged resources whose declared build I/O this plan did not measure. A
/// TOTAL list beside a PARTIAL prose sentence, both folded into the one
/// `disclosure` key, because "read `disclosure`" has to stay a complete
/// instruction.
pub(crate) fn print_plan_json(
    plan: &types::ExecutionPlan,
    config: &types::ForjarConfig,
    unconsulted: usize,
    refreshed: Option<&super::plan_refresh::RefreshOutcome>,
    version_pins: Option<serde_json::Value>,
) -> Result<(), String> {
    let changes: Vec<serde_json::Value> = plan
        .changes
        .iter()
        .map(|c| change_entry(c, config))
        .collect();
    let change_ids: std::collections::HashSet<&str> = plan
        .changes
        .iter()
        .map(|c| c.resource_id.as_str())
        .collect();
    let filtered_order: Vec<&str> = plan
        .execution_order
        .iter()
        .filter(|id| change_ids.contains(id.as_str()))
        .map(|s| s.as_str())
        .collect();
    let mut output = serde_json::json!({
        "name": plan.name,
        "to_create": plan.to_create,
        "to_update": plan.to_update,
        "to_destroy": plan.to_destroy,
        "unchanged": plan.unchanged,
        "execution_order": filtered_order,
        "changes": changes,
        // forjar#342: STATE THE QUANTIFIER THIS REPORT RANGES OVER. Both are
        // unconditional facts, because a machine consumer needs a TOTAL
        // function: `unconsulted_observations: 0` says "nothing observed",
        // while an absent key says "old binary", and a parser must be able to
        // tell those apart.
        // forjar#415: false iff `--refresh` consulted the machines; the
        // count below is then what the refresh did not measure.
        "lock_relative": refreshed.is_none(),
        "unconsulted_observations": unconsulted,
        // forjar#497: the same argument again — `unprobed: []` says "everything
        // was measured", an absent key says "older binary", and only the plan
        // knows which.
        "unprobed": plan.unprobed,
    });
    // The prose disclosure is present iff there is a blind spot to declare —
    // the contract's biconditional, and the reason it is not an unconditional
    // banner: noise is how a warning stops being read.
    // forjar#613: present iff the box was asked; `[]` means every pin matched.
    if let Some(pins) = version_pins {
        output["version_pins"] = pins;
    }
    if let Some(r) = refreshed {
        output["refresh"] = serde_json::json!({ "machines": r.machines, "drifted": r.drifted });
    }
    let disclosure = disclosure_for(plan, unconsulted, refreshed);
    if let Some(msg) = disclosure {
        output["disclosure"] = serde_json::json!(msg);
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&output).map_err(|e| format!("JSON error: {e}"))?
    );
    Ok(())
}

#[cfg(test)]
mod change_entry_tests {
    use super::*;
    use crate::core::types::{PlanAction, Resource, ResourceType};

    fn change(id: &str) -> types::PlannedChange {
        types::PlannedChange {
            resource_id: id.to_string(),
            machine: "web-1".to_string(),
            resource_type: ResourceType::Package,
            action: PlanAction::Create,
            description: format!("{id} changes"),
        }
    }

    fn config_with(id: &str, res: Resource) -> types::ForjarConfig {
        let mut config = types::ForjarConfig::default();
        config.resources.insert(id.to_string(), res);
        config
    }

    #[test]
    fn change_entry_carries_base_fields_and_no_metadata_for_an_unknown_resource() {
        let entry = change_entry(&change("pkg-a"), &types::ForjarConfig::default());
        assert_eq!(entry["resource_id"], "pkg-a");
        assert_eq!(entry["machine"], "web-1");
        assert_eq!(entry["description"], "pkg-a changes");
        assert_eq!(entry["action"], serde_json::json!(PlanAction::Create));
        assert_eq!(
            entry["resource_type"],
            serde_json::json!(ResourceType::Package)
        );
        assert!(entry.get("resource_group").is_none());
        assert!(entry.get("tags").is_none());
        assert!(entry.get("depends_on").is_none());
    }

    #[test]
    fn change_entry_adds_resource_group_only_when_declared() {
        let declared = Resource {
            resource_group: Some("edge".to_string()),
            ..Default::default()
        };
        let entry = change_entry(&change("a"), &config_with("a", declared));
        assert_eq!(entry["resource_group"], "edge");

        let undeclared = change_entry(&change("b"), &config_with("b", Resource::default()));
        assert!(undeclared.get("resource_group").is_none());
    }

    #[test]
    fn change_entry_adds_tags_from_one_tag_upward_and_omits_them_when_empty() {
        let none = change_entry(&change("c"), &config_with("c", Resource::default()));
        assert!(none.get("tags").is_none());

        let one = Resource {
            tags: vec!["db".to_string()],
            ..Default::default()
        };
        let entry = change_entry(&change("d"), &config_with("d", one));
        assert_eq!(entry["tags"], serde_json::json!(["db"]));

        let two = Resource {
            tags: vec!["api".to_string(), "web".to_string()],
            ..Default::default()
        };
        let entry = change_entry(&change("e"), &config_with("e", two));
        assert_eq!(entry["tags"], serde_json::json!(["api", "web"]));
    }

    #[test]
    fn change_entry_adds_depends_on_from_one_dependency_upward_and_omits_it_when_empty() {
        let none = change_entry(&change("f"), &config_with("f", Resource::default()));
        assert!(none.get("depends_on").is_none());

        let one = Resource {
            depends_on: vec!["base".to_string()],
            ..Default::default()
        };
        let entry = change_entry(&change("g"), &config_with("g", one));
        assert_eq!(entry["depends_on"], serde_json::json!(["base"]));

        let two = Resource {
            depends_on: vec!["net".to_string(), "dns".to_string()],
            ..Default::default()
        };
        let entry = change_entry(&change("h"), &config_with("h", two));
        assert_eq!(entry["depends_on"], serde_json::json!(["net", "dns"]));
    }
}
