//! FJ-005: Script generation — dispatch to resource handlers.
//! FJ-036: bashrs purification pipeline integrated (Invariant I8).

mod dispatch;
pub(crate) mod dispatch_guarded;
mod dispatch_read;

pub use dispatch::*;
pub use dispatch_guarded::{apply_script_mode, ApplyMode};
pub use dispatch_read::{apply_scripts_for_read, ReadMask, ReadScript};

#[cfg(test)]
mod test_fixtures;
#[cfg(test)]
mod tests_check_verdict;
#[cfg(test)]
mod tests_completeness;
#[cfg(test)]
mod tests_coverage;
#[cfg(test)]
mod tests_dispatch;
#[cfg(test)]
mod tests_dispatch_guarded;
#[cfg(test)]
mod tests_dispatch_read;
#[cfg(test)]
mod tests_phase_script_text;
#[cfg(test)]
mod tests_sudo;

/// FJ-038: emit the shell a resource generates, resolved as `apply` resolves it.
///
/// A resource whose real payload is synthesised shell cannot be dogfooded — or
/// debugged — unless the artifact can be got at. Lives here rather than in the
/// CLI dispatcher so the dispatcher stays a dispatcher.
///
/// # Errors
///
/// Returns `Err` when the config cannot be parsed, the resource does not exist,
/// or the phase is unknown, or the resource is secret-bearing (#1337).
pub fn emit_for_cli(file: &std::path::Path, resource: &str, phase: &str) -> Result<(), String> {
    let cfg = crate::core::parser::parse_and_validate(file)?;
    // #1337: a generated script carries every resolved value verbatim; a
    // secret-bearing resource is refused rather than printed to stdout.
    if let Some(raw) = cfg.resources.get(resource) {
        if crate::core::resolver::is_secret_bearing(raw, &cfg.params) {
            return Err(format!(
                "resource {resource} is sensitive or carries a secret; codegen does not print its script"
            ));
        }
    }
    let resolved = crate::core::resolver::resolve_all(
        &cfg.resources,
        &cfg.params,
        &cfg.machines,
        &cfg.secrets,
    );
    let r = resolved
        .get(resource)
        .ok_or_else(|| format!("no such resource: {resource}"))?;
    let script =
        phase_script_text(r, phase).map_err(crate::core::error::ForjarError::into_untyped)?;
    print!("{script}");
    Ok(())
}

/// FJ-CODEBUILD-001 section 4.3: the script text that one phase of a resolved
/// resource emits. `emit_for_cli` prints it; the text is returned, not printed,
/// so a caller can test it without parsing a config.
///
/// This function does not run the secret-bearing refusal (see `emit_for_cli`).
/// Its caller must have run that refusal first, which is why it is private to
/// this module.
///
/// # Errors
///
/// Returns `Err` when the phase is unknown or the generator refuses the
/// resource.
fn phase_script_text(
    resource: &crate::core::types::Resource,
    phase: &str,
) -> Result<String, crate::core::error::ForjarError> {
    let text = match phase {
        "apply" => apply_script(resource),
        "check" => check_script(resource),
        "state-query" => state_query_script(resource),
        // #334: the only phase that is safe to pipe to `sh`. `apply` emits the
        // INSTALLER — it grants the reclaim opt-in and, for `sudo: true`,
        // re-elevates — so the recipe once documented as a preview deleted.
        "reaper" => reaper_phase(resource),
        other => Err(format!("unknown phase: {other}")),
    };
    text.map_err(crate::core::error::ForjarError::from_untyped)
}

/// `--phase reaper`: the disk-budget reclaim pass on its own.
///
/// Scoped to `disk_budget` because it is the only resource whose apply script
/// wraps a separately-invokable, destructive body. Any other type is an error
/// rather than a silent fallback to `apply`, which is the shape that made the
/// documented preview delete in the first place (#334).
fn reaper_phase(r: &crate::core::types::Resource) -> Result<String, String> {
    if r.resource_type != crate::core::types::ResourceType::DiskBudget {
        return Err(format!(
            "phase `reaper` is only defined for disk_budget resources, not {}",
            r.resource_type
        ));
    }
    crate::resources::disk_budget::reaper_script(r)
}
