//! Plan command.

use super::apply_helpers::*;
use super::helpers::*;
use super::helpers_state::*;
pub(crate) use super::plan_version_pins::PlanVersionPins;
use super::print_helpers::*;
use super::workspace::*;
use crate::core::error::ForjarError;
use crate::core::plan_selectors::PlanSelectors;
use crate::core::{planner, resolver, types};
use std::path::Path;

#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_plan(
    file: &Path,
    state_dir: &Path,
    machine_filter: Option<&str>,
    resource_filter: Option<&str>,
    tag_filter: Option<&str>,
    json: bool,
    verbose: bool,
    output_dir: Option<&Path>,
    env_file: Option<&Path>,
    workspace: Option<&str>,
    no_diff: bool,
    target: Option<&str>,
    cost: bool,
    what_if: &[String],
    plan_out: Option<&Path>,
    why: bool,
    // GH-214: `-g` printed "not yet implemented … Flag ignored" and then the
    // whole plan. It is a real filter now, so it has to reach the planner.
    group_filter: Option<&str>,
) -> Result<(), String> {
    cmd_plan_with_pins(
        file,
        state_dir,
        machine_filter,
        resource_filter,
        tag_filter,
        json,
        verbose,
        output_dir,
        env_file,
        workspace,
        no_diff,
        target,
        cost,
        what_if,
        plan_out,
        why,
        group_filter,
        &[],
        false,
        PlanVersionPins::Skip,
    )
}

/// `cmd_plan`, plus forjar#415's `--refresh` (when `refresh` is set, the locks
/// are checked against the host before the planner sees them; see
/// `plan_refresh`) and forjar#613 (ask each versioned binary the plan covers
/// for its live `--version` and print the pins that disagree). The `forjar
/// plan` CLI always comes through here, with `Check` unless `--offline`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_plan_with_pins(
    file: &Path,
    state_dir: &Path,
    machine_filter: Option<&str>,
    resource_filter: Option<&str>,
    tag_filter: Option<&str>,
    json: bool,
    verbose: bool,
    output_dir: Option<&Path>,
    env_file: Option<&Path>,
    workspace: Option<&str>,
    no_diff: bool,
    target: Option<&str>,
    cost: bool,
    what_if: &[String],
    plan_out: Option<&Path>,
    why: bool,
    // GH-214: `-g` printed "not yet implemented … Flag ignored" and then the
    // whole plan. It is a real filter now, so it has to reach the planner.
    group_filter: Option<&str>,
    // fleetops-2: `apply --param KEY=VALUE`, same handler, same precedence.
    param_overrides: &[String],
    refresh: bool,
    version_pins: PlanVersionPins,
) -> Result<(), String> {
    let mut config = parse_and_validate(file)?;
    crate::core::parser::refuse_unrun_gates(&config).map_err(ForjarError::into_message)?;

    // FJ-333: Apply hypothetical param overrides
    apply_what_if_overrides(&mut config, what_if)?;
    if let Some(path) = env_file {
        load_env_params(&mut config, path)?;
    }
    inject_workspace_param(&mut config, workspace);
    let data_faults = super::data_isolation::resolve_isolated(&mut config);
    // fleetops-2: after env-file/workspace/data sources, exactly where `apply`
    // applies them, so `--param` wins and plan describes the apply.
    apply_param_overrides(&mut config, param_overrides)?;

    // Refs #363: SEAL OVER THE CONFIG `apply` REBUILDS, NOT THE ONE THE PLANNER RAN.
    //
    // `save_plan_file` hands this value to `plan_seal::seal`, whose config leg
    // is `config_hash::config_hash` over the WHOLE `ForjarConfig`. Below this
    // line the config is NARROWED twice — `--target` retains one resource plus
    // its transitive deps, and `strip_unrequested_phony` removes every
    // unrequested phony resource. `apply --plan-file` rebuilds the config from
    // the file and stops after `resolve_data_sources`
    // (`apply_from_plan::prepare_config`), so it recomputes the leg over the
    // UNNARROWED config and the two can never agree. Measured: a config with
    // one `phony: true` resource planned and applied back-to-back, nothing
    // changed in between,
    //
    //     error: PLAN_HASH_MISMATCH: the config changed since the plan was
    //     sealed (config leg: expected blake3:48529cd5…, got blake3:76887d58…)
    //
    // Sharper than "the hashes differ": the sealed document DENOTED a different
    // config from the one it was planned from. The plan file written from a
    // config holding a phony `cleanup` applied cleanly against a config with
    // `cleanup` physically deleted, so two configs differing only in their
    // phony resources sealed identically — a small forgery surface this closes.
    //
    // Only the SEAL takes this value. The plan BODY stays narrowed, which is
    // what `apply_from_plan::replan` reproduces (it performs the same phony
    // strip before re-planning), so the diff leg still agrees.
    //
    // The snapshot sits here and not one line earlier or later on purpose: the
    // four mutations above are exactly `prepare_config`'s, in the same order,
    // minus `--what-if` — which is why `plan --what-if … --out` keeps being
    // refused at apply time, as it must be. Nothing below mutates `config`
    // except the two narrowings.
    let seal_config = config.clone();

    // FJ-285: --target filters config to one resource + transitive deps
    if let Some(target_id) = target {
        let keep = collect_transitive_deps(&config, target_id)?;
        config.resources.retain(|k, _| keep.contains(k));
    }

    if verbose {
        eprintln!(
            "Planning {} ({} machines, {} resources)",
            config.name,
            config.machines.len(),
            config.resources.len()
        );
    }
    // forjar#415: a sealed plan is re-planned by `apply --plan-file` against
    // the locks ON DISK, which `--refresh` never writes — so the diff leg of a
    // refreshed plan could never verify. Refuse the pair by name.
    // A sealed plan is re-checked by `apply --plan-file`, which rebuilds the
    // config WITHOUT `--param`, so a seal over overridden params can never
    // verify (PLAN_HASH_MISMATCH). Refuse the pair up front, by name.
    if !param_overrides.is_empty() && plan_out.is_some() {
        return Err(
            "plan --param --out: a sealed plan is re-checked by `apply --plan-file`, \
             which rebuilds the config without --param, so it could never apply. \
             Put the value in the config or --env-file and plan again, or drop --out."
                .to_string(),
        );
    }
    if refresh && plan_out.is_some() {
        return Err(
            "plan --refresh --out: a sealed plan is re-checked against the locks on \
             disk, which --refresh does not write, so it could never apply. Run \
             `forjar apply --refresh` instead, or `forjar drift` and then `plan --out`."
                .to_string(),
        );
    }
    // GH-880: no state directory at all is an error, not "everything is an add".
    if let Some(refusal) = super::state_visibility::missing_state_refusal(state_dir) {
        return Err(refusal);
    }
    // Load existing locks so plan shows accurate Create vs Update vs NoOp
    let mut locks = load_machine_locks(&config, state_dir, machine_filter)?;

    // GH-273: say WHERE state came from, and when there was none.
    super::state_visibility::report(state_dir, &config, &locks);
    // FJ-2725: phony resources are goal-only; a bulk plan must not report them
    // as perpetual changes, or `plan` never reaches "0 to change" again.
    super::apply_selection::strip_unrequested_phony(&mut config, &[]);
    // forjar#415: consult the host. After the narrowing above, so `--target`
    // and the phony strip narrow what is queried; before the planner, which
    // stays a function of (config, locks) and simply receives refreshed locks.
    let refreshed =
        refresh.then(|| super::plan_refresh::refresh_locks_for_plan(&config, &mut locks));
    // Refs #358: the selector set is a value now, because a saved plan has to
    // RECORD it — `apply --plan-file` re-plans under a document's own filters
    // to check what it claims, and a filtered plan is otherwise indistinguishable
    // from one an editor deleted lines out of.
    // GH-214: -r and -g used to print "not yet implemented … Flag ignored"
    // followed by the whole plan, while `apply -r/-g` filtered correctly.
    let selectors = PlanSelectors::new(machine_filter, resource_filter, tag_filter, group_filter);
    let plan = super::plan_compute::plan_filtered(&config, &locks, &selectors)?;

    if let Some(dir) = output_dir {
        export_selected_scripts(&config, dir, &selectors, &plan)?;
    }

    // FJ-1250: Write plan to file for later execution
    //
    // forjar#370 asked whether producing the artifact should require operator
    // authorization too. Decided explicitly: NO, and this comment is the
    // decision, not an omission.
    //
    // A plan file is unauthenticated data. Any user can write one in a text
    // editor, so an attacker never needs `forjar plan --out` to obtain one —
    // gating production buys nothing an attacker cannot route around, while
    // costing something real: `plan` is one of the nine ReadOnly verbs
    // (`src/verb/registry.rs`), and `allowed_operators` is an apply-time gate
    // (FJ-2300). Making a read refuse for an unauthorized reader would break
    // that contract for the sake of a check with no defensive value. The gate
    // that IS load-bearing is at execution, and it now runs there —
    // `cmd_apply_from_plan` checks before it reads the plan file at all.
    if let Some(out_path) = plan_out {
        // A sealed plan is applied by `apply --plan-file`, which re-resolves
        // data sources strictly and would fail on the same source. Sealing a
        // partial plan would hand out a file nothing can apply, so refuse.
        if !data_faults.is_empty() {
            return super::data_isolation::fail_if_any(&data_faults).map_err(|e| {
                let e = e.into_message();
                format!("{e} (no plan file written: `apply --plan-file` cannot apply a plan with a failed data source)")
            });
        }
        // Refs #363: `seal_config`, not `config` — see the snapshot above.
        super::plan_file::save_plan_file(
            &plan,
            &selectors,
            &seal_config,
            file,
            state_dir,
            out_path,
        )?;
        println!("Plan saved to {}", out_path.display());
        return super::data_isolation::fail_if_any(&data_faults).map_err(ForjarError::into_message);
    }

    if why {
        // GH-214: explain only what the (possibly filtered) plan contains, so
        // `--why` cannot contradict the plan printed beside it.
        print_why_explanation(&config, &locks, &plan.execution_order, tag_filter);
    }

    // Refs forjar#853: the output half is a function of its own so this one
    // stays under the complexity gate; no logic moved.
    super::plan_render::render_plan(
        &plan,
        &config,
        &locks,
        &super::plan_render::PlanRender {
            json,
            no_diff,
            cost,
            machine_filter,
            version_pins,
        },
        refreshed.as_ref(),
    )?;

    super::data_isolation::fail_if_any(&data_faults).map_err(ForjarError::into_message)
}

/// forjar#674: the scripts of the resources this plan selected, not of the
/// whole config — `plan -r R` failed on an unrelated resource's secret.
fn export_selected_scripts(
    config: &types::ForjarConfig,
    dir: &Path,
    selectors: &PlanSelectors,
    plan: &types::ExecutionPlan,
) -> Result<(), String> {
    let selected: Option<std::collections::BTreeSet<String>> = (!selectors.is_unfiltered())
        .then(|| plan.changes.iter().map(|c| c.resource_id.clone()).collect());
    export_scripts(config, dir, selected.as_ref())
}

/// FJ-333: Decides what the hypothetical params are for this run — parses each
/// `--what-if KEY=VALUE` onto the config and announces the set that was applied.
/// Rejects a pair without `=`. Lifted out of `cmd_plan` because it is the one
/// place the command validates its own argument syntax, and it is self-contained.
fn apply_what_if_overrides(
    config: &mut types::ForjarConfig,
    what_if: &[String],
) -> Result<(), String> {
    for kv in what_if {
        if let Some((key, value)) = kv.split_once('=') {
            config.params.insert(
                key.to_string(),
                serde_yaml_ng::Value::String(value.to_string()),
            );
        } else {
            return Err(format!(
                "invalid --what-if format '{kv}': expected KEY=VALUE"
            ));
        }
    }
    if !what_if.is_empty() {
        println!(
            "{}",
            dim(&format!(
                "[what-if] Hypothetical params: {}",
                what_if.join(", ")
            ))
        );
    }
    Ok(())
}

/// FJ-312: Compute and print change cost summary.
fn type_weight(t: &types::ResourceType) -> u32 {
    match t {
        types::ResourceType::Package => 3,
        types::ResourceType::Service => 3,
        types::ResourceType::Mount => 4,
        types::ResourceType::Docker | types::ResourceType::Pepita => 5,
        types::ResourceType::User => 3,
        types::ResourceType::Network => 2,
        types::ResourceType::Gpu => 4,
        types::ResourceType::Model => 5,
        types::ResourceType::Cron => 2,
        _ => 1, // file, recipe
    }
}

pub(crate) fn print_plan_cost(plan: &types::ExecutionPlan) {
    let total_cost: u32 = plan
        .changes
        .iter()
        .map(|c| type_weight(&c.resource_type))
        .sum();
    let destroy_cost: u32 = plan
        .changes
        .iter()
        .filter(|c| c.action == types::PlanAction::Destroy)
        .map(|c| type_weight(&c.resource_type) * 2) // destructive = 2x
        .sum();
    println!(
        "\nCost: {} total (create/update: {}, destroy: {})",
        total_cost + destroy_cost,
        total_cost,
        destroy_cost
    );
    if destroy_cost > 10 {
        println!(
            "  {} High destructive cost — consider --dry-run first",
            red("!")
        );
    }
}

/// FJ-344: Compact one-line-per-resource plan output.
pub(crate) fn cmd_plan_compact(
    file: &Path,
    state_dir: &Path,
    machine_filter: Option<&str>,
    json: bool,
) -> Result<(), String> {
    let config = parse_and_validate(file)?;
    let execution_order = resolver::build_execution_order(&config)?;
    let locks = load_machine_locks(&config, state_dir, machine_filter)?;
    let plan = planner::plan(&config, &execution_order, &locks, None);

    if json {
        let compact: Vec<serde_json::Value> = plan
            .changes
            .iter()
            .map(|c| {
                serde_json::json!({
                    "resource": c.resource_id,
                    "action": format!("{:?}", c.action),
                    "machine": c.machine,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&compact).unwrap_or_default()
        );
    } else {
        for change in &plan.changes {
            let icon = match change.action {
                types::PlanAction::Create => green("+"),
                types::PlanAction::Update => yellow("~"),
                types::PlanAction::Destroy => red("-"),
                types::PlanAction::NoOp => dim("="),
            };
            println!("  {} {} ({})", icon, change.resource_id, change.machine,);
        }
        println!(
            "\n{} change(s)",
            plan.changes
                .iter()
                .filter(|c| c.action != types::PlanAction::NoOp)
                .count()
        );
    }

    Ok(())
}

/// FJ-1379: Print per-resource --why explanation.
fn print_why_explanation(
    config: &types::ForjarConfig,
    locks: &std::collections::HashMap<String, types::StateLock>,
    execution_order: &[String],
    tag_filter: Option<&str>,
) {
    println!("\n{}", bold("Change Explanations (--why):"));
    let reasons = collect_why_reasons(config, locks, execution_order, tag_filter);
    for reason in &reasons {
        let icon = action_icon(&reason.action);
        println!("  {} {} on {}", icon, reason.resource_id, reason.machine);
        for r in &reason.reasons {
            println!("    {}", dim(&format!("- {r}")));
        }
    }
    println!();
}

/// Collect non-noop change reasons for all matching resources.
fn collect_why_reasons(
    config: &types::ForjarConfig,
    locks: &std::collections::HashMap<String, types::StateLock>,
    execution_order: &[String],
    tag_filter: Option<&str>,
) -> Vec<crate::core::planner::why::ChangeReason> {
    use crate::core::planner::why;
    let mut results = Vec::new();
    for resource_id in execution_order {
        let Some(resource) = config.resources.get(resource_id) else {
            continue;
        };
        if let Some(tag) = tag_filter {
            if !resource.tags.iter().any(|t| t == tag) {
                continue;
            }
        }
        // GH-212: explain the RESOLVED resource. Comparing the raw config
        // against a lock that stores resolved values produced nonsense like
        // "path changed: /tmp/x/a.txt -> {{params.sandbox}}/a.txt".
        let resolved = crate::core::resolver::resolve_or_fallback(
            resource_id,
            resource,
            &config.params,
            &config.machines,
            &config.secrets,
        );
        for machine_name in resource.machine.iter() {
            let reason = why::explain_why(resource_id, &resolved, machine_name, locks);
            if reason.action != types::PlanAction::NoOp {
                results.push(reason);
            }
        }
    }
    results
}

/// Action icon for display.
fn action_icon(action: &types::PlanAction) -> String {
    match action {
        types::PlanAction::Create => green("+"),
        types::PlanAction::Update => yellow("~"),
        types::PlanAction::Destroy => red("-"),
        types::PlanAction::NoOp => dim("="),
    }
}

#[cfg(test)]
#[path = "plan_tests_selector_scope.rs"]
mod tests_selector_scope;

#[cfg(test)]
#[path = "plan_tests_why_filter.rs"]
mod tests_why_filter;
