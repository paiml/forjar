//! Plan printing and diff display helpers.

use super::helpers::*;
use crate::core::{codegen, resolver, types};
use std::path::Path;

/// Format the action symbol for a plan change.
fn action_symbol(action: &types::PlanAction) -> String {
    match action {
        types::PlanAction::Create => green("+"),
        types::PlanAction::Update => yellow("~"),
        types::PlanAction::Destroy => red("-"),
        types::PlanAction::NoOp => dim(" "),
    }
}

/// Format the description text for a plan change with color.
fn action_desc(action: &types::PlanAction, description: &str) -> String {
    match action {
        types::PlanAction::Create => green(description),
        types::PlanAction::Update => yellow(description),
        types::PlanAction::Destroy => red(description),
        types::PlanAction::NoOp => dim(description),
    }
}

/// The content a plan change diffs against, with templates resolved (#1282).
///
/// Reads the RESOLVED resource, as `plan.rs` does (GH-212): the raw config
/// still holds `{{params.*}}`, which would otherwise leak into the diff.
/// Returns `(new_content, old_content)`; `old_content` is read from the
/// resolved `path` on Update only. `None` when there is nothing to diff.
pub(crate) fn change_content_diff(
    change: &types::PlannedChange,
    config: &types::ForjarConfig,
) -> Option<(String, Option<String>)> {
    if !matches!(
        change.action,
        types::PlanAction::Create | types::PlanAction::Update
    ) {
        return None;
    }
    if content_withheld(change, config) {
        return None;
    }
    let resource = config.resources.get(&change.resource_id)?;
    let resolved = resolver::resolve_or_fallback(
        &change.resource_id,
        resource,
        &config.params,
        &config.machines,
        &config.secrets,
    );
    let content = resolved.content?;
    let old_content = if matches!(change.action, types::PlanAction::Update) {
        resolved
            .path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
    } else {
        None
    };
    Some((content, old_content))
}

/// True when a change's content must never reach the terminal: the resource is
/// `sensitive: true`, or its raw content names a `{{secrets.*}}` value. Resolving
/// the diff content (#1282) resolves secrets too, so without this `forjar plan`
/// printed a decrypted credential.
pub(crate) fn content_withheld(
    change: &types::PlannedChange,
    config: &types::ForjarConfig,
) -> bool {
    config
        .resources
        .get(&change.resource_id)
        .is_some_and(|r| r.sensitive || r.content.as_deref().is_some_and(names_secret))
}

/// True when a template in `content` names a secret. The resolver trims the key
/// between the braces, so the check must too: `{{ secrets.x }}` and
/// `{{\tsecrets.x}}` resolve exactly like `{{secrets.x}}`.
fn names_secret(content: &str) -> bool {
    content.match_indices("{{").any(|(open, _)| {
        content[open + 2..]
            .split("}}")
            .next()
            .is_some_and(|inner| inner.trim().starts_with("secrets."))
    })
}

/// Print a single plan change entry, including optional content diff.
fn print_plan_change(change: &types::PlannedChange, config: Option<&types::ForjarConfig>) {
    println!(
        "  {} {}",
        action_symbol(&change.action),
        action_desc(&change.action, &change.description)
    );

    // FJ-255/274: Show content diff for file resources on create/update
    if let Some((content, old_content)) = config.and_then(|cfg| change_content_diff(change, cfg)) {
        print_content_diff(&content, &change.action, old_content.as_deref());
    } else if config.is_some_and(|cfg| content_withheld(change, cfg)) {
        println!("    (content withheld: sensitive or carries a secret)");
    }
}

/// Format a count with color: non-zero values get colored, zero stays plain.
fn colored_count(count: u32, color_fn: fn(&str) -> String) -> String {
    if count > 0 {
        color_fn(&count.to_string())
    } else {
        count.to_string()
    }
}

/// How many locked resources carry observed state that `plan` did not consult.
///
/// forjar#342. `plan` compares the config to the LOCK; `drift` compares the
/// lock to the HOST. Both are correct for the question they answer, and they
/// disagree about the same machine — on intel, `plan` reported 52 changes while
/// `drift` found 28 drifted resources, and neither number contains the other.
///
/// This counts what plan is BLIND TO, not what is wrong. A resource is counted
/// when its lock entry holds an observation from the target, because that is
/// exactly the state a lock-relative diff cannot range over. It says nothing
/// about whether that resource has drifted — establishing that requires
/// reaching the machine, which is `drift`'s job and deliberately not plan's.
pub(crate) fn unconsulted_observations(
    locks: &std::collections::HashMap<String, types::StateLock>,
) -> usize {
    locks
        .values()
        .flat_map(|l| l.resources.values())
        .filter(|rl| rl.observed_state().is_some())
        .count()
}

/// State the quantifier this report ranges over.
///
/// SILENCE IS THE BUG. `plan` printing `0 to change` reads as "nothing is
/// wrong", when it means "nothing in the lock disagrees with the config" — and
/// the mutated-file case proves those are different claims. Naming the blind
/// spot converts an absence into a statement.
///
/// Produced for a CLEAN plan too, on purpose: the dangerous case is precisely
/// the one where plan has nothing to report. A disclosure that only appeared
/// alongside pending changes would be missing exactly when it is needed.
///
/// forjar#342: this is a VALUE, not a `println!`. It was written as a
/// side-effecting printer, so the only way to consume it was to be inside
/// `print_plan` — which is why the disclosure reached the TTY rendering and
/// structurally could not reach `plan --json` or the MCP/HTTP `plan` verb.
/// Returning `None` at zero is the contract's biconditional, not an
/// optimisation: an unconditional banner is noise, and noise is how a warning
/// stops being read.
pub(crate) fn scope_disclosure(unconsulted: usize) -> Option<String> {
    if unconsulted == 0 {
        return None;
    }
    Some(format!(
        "This plan is lock-relative: it compares the config to the lock, and \
         did not\ncontact any machine. {unconsulted} locked resource(s) carry \
         state observed on a\ntarget that this plan did not consult — run \
         `forjar drift` for what the machines\nactually hold."
    ))
}

/// Print the disclosure, when there is one.
fn print_scope_disclosure(unconsulted: usize) {
    if let Some(msg) = scope_disclosure(unconsulted) {
        println!("\n{msg}");
    }
}

/// Name what this plan did not MEASURE.
///
/// forjar#497. `determine_present_action` lets an observed probe override a
/// matching config hash and falls through to the hash comparison when there is
/// no probe, so "probed, nothing stale" and "never probed" both plan `NoOp`.
/// The probe is only taken for machines this host answers for, so every
/// converged task on an SSH target has read as `unchanged` however far its
/// declared inputs moved. The action is deliberately unchanged — rebuilding
/// every unprobed resource would break f(f(x)) = f(x) at the plan level — so
/// the disclosure is the whole fix.
///
/// A VALUE, not a `println!`, for the forjar#342 reason directly above: a
/// side-effecting printer can only be consumed from inside `print_plan`, which
/// is exactly how the first disclosure failed to reach `--json` and the verb
/// surface. `None` when the census is empty is the contract's biconditional,
/// not an optimisation.
///
/// The count is of what the plan is BLIND to. It must never read as "N
/// drifted": whether those inputs moved is precisely what was not measured.
pub(crate) fn unprobed_disclosure(unprobed: &[types::UnprobedResource]) -> Option<String> {
    if unprobed.is_empty() {
        return None;
    }
    let mut entries = String::new();
    for u in unprobed {
        if !entries.is_empty() {
            entries.push_str("; ");
        }
        entries.push_str(&format!("{}@{} ({})", u.resource_id, u.machine, u.reason));
    }
    Some(format!(
        "This plan did not measure the declared build inputs or artifacts of {} \
         converged\nresource(s) — `unchanged` for them is config-relative only: \
         {entries}. Run\n`forjar apply --refresh` to re-check them on their machines, \
         or `forjar drift` for what\nthe machines actually hold.",
        unprobed.len()
    ))
}

/// Print the unprobed census, when there is one.
fn print_unprobed_disclosure(unprobed: &[types::UnprobedResource]) {
    if let Some(msg) = unprobed_disclosure(unprobed) {
        println!("\n{msg}");
    }
}

/// The plan's disclosures as ONE value: what it did not consult (forjar#342)
/// and what it did not measure (forjar#497), folded the way every surface
/// must fold them. `None` iff both are empty. `plan --json` and the MCP layer
/// call this rather than composing the two themselves, so the fold cannot
/// drift between surfaces.
pub(crate) fn plan_disclosure(
    unconsulted: usize,
    unprobed: &[types::UnprobedResource],
) -> Option<String> {
    fold_plan_disclosure(scope_disclosure(unconsulted), unprobed)
}

/// THE fold, with the scope sentence supplied: `plan_disclosure` hands it the
/// lock-relative one, and forjar#415's `plan --refresh` hands it the refreshed
/// one (the lock-relative sentence would be false there). Both surfaces fold
/// through here, so the two cannot drift apart.
pub(crate) fn fold_plan_disclosure(
    scope: Option<String>,
    unprobed: &[types::UnprobedResource],
) -> Option<String> {
    crate::core::unattended::merge_disclosures(scope, unprobed_disclosure(unprobed))
}

/// Print the plan summary line.
fn print_plan_summary(plan: &types::ExecutionPlan) {
    println!(
        "Plan: {} to add, {} to change, {} to destroy, {} unchanged.",
        colored_count(plan.to_create, green),
        colored_count(plan.to_update, yellow),
        colored_count(plan.to_destroy, red),
        plan.unchanged
    );
}

/// Display a plan to stdout.
/// If `config` is Some, show content diff for file resources (FJ-255).
pub(crate) fn print_plan(
    plan: &types::ExecutionPlan,
    machine_filter: Option<&str>,
    config: Option<&types::ForjarConfig>,
    unconsulted: usize,
) {
    println!("Planning: {} ({} resources)", plan.name, plan.changes.len());
    println!();

    let mut current_machine = String::new();
    for change in &plan.changes {
        if let Some(filter) = machine_filter {
            if change.machine != filter {
                continue;
            }
        }
        if change.machine != current_machine {
            current_machine.clone_from(&change.machine);
            println!("{current_machine}:");
        }
        print_plan_change(change, config);
    }

    println!();
    print_plan_summary(plan);
    print_scope_disclosure(unconsulted);
    print_unprobed_disclosure(&plan.unprobed);
}

/// FJ-255/274: Print a content diff block for a file resource.
/// For Creates: shows all new lines with `+` prefix.
/// For Updates with known old content (FJ-274): shows unified diff.
/// Limited to 50 lines; truncated with "[... N more lines]".
pub(crate) fn print_content_diff(
    content: &str,
    action: &types::PlanAction,
    old_content: Option<&str>,
) {
    // FJ-274: For updates with old content, show unified diff
    if matches!(action, types::PlanAction::Update) {
        if let Some(old) = old_content {
            print_unified_diff(old, content);
            return;
        }
    }

    let lines: Vec<&str> = content.lines().collect();
    let prefix = match action {
        types::PlanAction::Create => "+",
        types::PlanAction::Update => "~",
        _ => " ",
    };
    let max_lines = 50;
    let show = lines.len().min(max_lines);
    println!("    ---");
    for line in &lines[..show] {
        println!("    {prefix} {line}");
    }
    if lines.len() > max_lines {
        println!("    [... {} more lines]", lines.len() - max_lines);
    }
    println!("    ---");
}

/// FJ-274: Print a simple unified diff between old and new content.
pub(crate) fn print_unified_diff(old: &str, new: &str) {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let max_lines = 50;
    let mut shown = 0;

    println!("    ---");
    // Simple line-by-line comparison
    let max_len = old_lines.len().max(new_lines.len());
    for i in 0..max_len {
        if shown >= max_lines {
            println!("    [... {} more lines]", max_len - shown);
            break;
        }
        match (old_lines.get(i), new_lines.get(i)) {
            (Some(o), Some(n)) if o == n => {
                println!("      {o}");
                shown += 1;
            }
            (Some(o), Some(n)) => {
                println!("    {} {}", red("-"), o);
                println!("    {} {}", green("+"), n);
                shown += 2;
            }
            (Some(o), None) => {
                println!("    {} {}", red("-"), o);
                shown += 1;
            }
            (None, Some(n)) => {
                println!("    {} {}", green("+"), n);
                shown += 1;
            }
            (None, None) => break,
        }
    }
    println!("    ---");
}

/// Export generated scripts (check, apply, state_query) to a directory for auditing.
///
/// Params and machine refs are resolved before export; secrets are NOT
/// (forjar#674): each `{{secrets.<key>}}` is written as
/// `FORJAR_REDACTED_SECRET_<key>`, so no exported script holds a secret and
/// none needs the provider to be generated. An `ENC[age,...]` literal is
/// written as it stands, never decrypted. `selected` is the filtered plan's
/// resource ids (`-r/-m/-g/-t`); `None` exports every resource.
pub(crate) fn export_scripts(
    config: &types::ForjarConfig,
    dir: &Path,
    selected: Option<&std::collections::BTreeSet<String>>,
) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("cannot create output dir {}: {}", dir.display(), e))?;

    let redacted = types::SecretsConfig {
        provider: Some(resolver::EXPORT_REDACTED_SECRET_PROVIDER.to_string()),
        ..config.secrets.clone()
    };
    let mut count = 0;
    for (id, resource) in &config.resources {
        if selected.is_some_and(|ids| !ids.contains(id)) {
            continue;
        }
        let resolved = resolver::resolve_resource_templates_with_secrets(
            resource,
            &config.params,
            &config.machines,
            &redacted,
        )?;

        // Sanitize resource ID for filesystem (replace / with --)
        let safe_id = id.replace('/', "--");

        // FJ-297: Build metadata header for exported scripts
        let machine_str = match &resource.machine {
            types::MachineTarget::Single(m) => m.clone(),
            types::MachineTarget::Multiple(ms) => ms.join(","),
        };
        let mut header = format!(
            "# forjar: {} ({})\n# machine: {}\n# type: {}\n",
            id, config.name, machine_str, resource.resource_type
        );
        if let Some(ref rg) = resource.resource_group {
            header.push_str(&format!("# group: {rg}\n"));
        }
        if !resource.tags.is_empty() {
            header.push_str(&format!("# tags: {}\n", resource.tags.join(", ")));
        }
        if !resource.depends_on.is_empty() {
            header.push_str(&format!(
                "# depends_on: {}\n",
                resource.depends_on.join(", ")
            ));
        }

        if let Ok(script) = codegen::check_script(&resolved) {
            let path = dir.join(format!("{safe_id}.check.sh"));
            std::fs::write(&path, format!("{header}{script}"))
                .map_err(|e| format!("write {}: {}", path.display(), e))?;
            count += 1;
        }

        if let Ok(script) = codegen::apply_script(&resolved) {
            let path = dir.join(format!("{safe_id}.apply.sh"));
            std::fs::write(&path, format!("{header}{script}"))
                .map_err(|e| format!("write {}: {}", path.display(), e))?;
            count += 1;
        }

        if let Ok(script) = codegen::state_query_script(&resolved) {
            let path = dir.join(format!("{safe_id}.state_query.sh"));
            std::fs::write(&path, format!("{header}{script}"))
                .map_err(|e| format!("write {}: {}", path.display(), e))?;
            count += 1;
        }
    }

    println!("Exported {} scripts to {}", count, dir.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #1282: the content diff must show resolved `{{params.*}}`, not the raw template.
    #[test]
    fn change_content_diff_resolves_params() {
        let yaml = "version: \"1.0\"\nname: t\nparams:\n  sandbox: /tmp/x\nmachines:\n  m:\n    hostname: m\n    addr: 127.0.0.1\nresources:\n  a:\n    type: file\n    machine: m\n    path: \"{{params.sandbox}}/a.txt\"\n    content: \"hi {{params.sandbox}}\"\n";
        let cfg = crate::core::parser::parse_config(yaml).expect("parse");
        let change = types::PlannedChange {
            resource_id: "a".to_string(),
            resource_type: types::ResourceType::File,
            machine: "m".to_string(),
            action: types::PlanAction::Create,
            description: "create a".to_string(),
        };
        let (content, old) = change_content_diff(&change, &cfg).expect("diff");
        assert_eq!(content, "hi /tmp/x");
        assert!(!content.contains("{{params."));
        assert!(old.is_none());
    }

    /// #1282 regression: resolving the diff content resolved `{{secrets.*}}` too, so
    /// `forjar plan` printed a sops-decrypted credential to the terminal (measured on
    /// paiml/infra machines/unas/forjar.yaml, 2026-11-27). A content that names a
    /// secret, or a `sensitive: true` resource, is never diffed.
    #[allow(clippy::disallowed_methods)]
    #[test]
    fn change_content_diff_withholds_secrets() {
        std::env::set_var("FORJAR_SECRET_PLAN_DIFF_PROBE_1327", "s3cr3t-plan-diff");
        let base = "version: \"1.0\"\nname: t\nsecrets:\n  provider: env\nmachines:\n  m:\n    hostname: m\n    addr: 127.0.0.1\nresources:\n  a:\n    type: file\n    machine: m\n    path: /tmp/forjar-plan-diff-probe-1327\n";
        let change = types::PlannedChange {
            resource_id: "a".to_string(),
            resource_type: types::ResourceType::File,
            machine: "m".to_string(),
            action: types::PlanAction::Create,
            description: "create a".to_string(),
        };
        let secret =
            format!("{base}    content: \"password={{{{secrets.plan-diff-probe-1327}}}}\"\n");
        let cfg = crate::core::parser::parse_config(&secret).expect("parse");
        assert!(change_content_diff(&change, &cfg).is_none());
        assert!(content_withheld(&change, &cfg));

        let sensitive = format!("{base}    sensitive: true\n    content: \"plain\"\n");
        let cfg = crate::core::parser::parse_config(&sensitive).expect("parse");
        assert!(change_content_diff(&change, &cfg).is_none());
        assert!(content_withheld(&change, &cfg));

        let plain = format!("{base}    content: \"plain\"\n");
        let cfg = crate::core::parser::parse_config(&plain).expect("parse");
        assert_eq!(change_content_diff(&change, &cfg).expect("diff").0, "plain");
        assert!(!content_withheld(&change, &cfg));
        std::env::remove_var("FORJAR_SECRET_PLAN_DIFF_PROBE_1327");
    }

    /// The resolver trims the key inside `{{ }}`, so `{{ secrets.x }}` (spaced, or
    /// tab-separated) resolves to the same credential as `{{secrets.x}}`. The
    /// withhold check must see through that spacing too.
    #[allow(clippy::disallowed_methods)]
    #[test]
    fn change_content_diff_withholds_spaced_secrets() {
        std::env::set_var("FORJAR_SECRET_PLAN_DIFF_PROBE_1337", "s3cr3t-spaced-probe");
        let base = "version: \"1.0\"\nname: t\nsecrets:\n  provider: env\nmachines:\n  m:\n    hostname: m\n    addr: 127.0.0.1\nresources:\n  a:\n    type: file\n    machine: m\n    path: /tmp/a\n";
        let change = types::PlannedChange {
            resource_id: "a".to_string(),
            resource_type: types::ResourceType::File,
            machine: "m".to_string(),
            action: types::PlanAction::Create,
            description: "create a".to_string(),
        };
        for spaced in [
            "{{ secrets.plan-diff-probe-1337 }}",
            "{{secrets.plan-diff-probe-1337 }}",
            "{{ secrets.plan-diff-probe-1337}}",
            "{{\tsecrets.plan-diff-probe-1337\t}}",
        ] {
            let yaml = format!("{base}    content: \"password={spaced}\"\n");
            let cfg = crate::core::parser::parse_config(&yaml).expect("parse");
            assert!(
                change_content_diff(&change, &cfg).is_none(),
                "diff printed for {spaced}"
            );
            assert!(content_withheld(&change, &cfg), "not withheld: {spaced}");
        }
        // A brace pair that merely contains the word is not a secret reference.
        let plain = format!("{base}    content: \"text {{{{ params.secrets }}}} done\"\n");
        let cfg = crate::core::parser::parse_config(&plain).expect("parse");
        assert!(!content_withheld(&change, &cfg));
        std::env::remove_var("FORJAR_SECRET_PLAN_DIFF_PROBE_1337");
    }
}
