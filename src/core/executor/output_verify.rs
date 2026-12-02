//! FJ-2731 (PMAT-200): a task that declares outputs must produce them.
//!
//! # The defect
//!
//! `apply`'s success test was the script's exit code and nothing else. A task
//! could exit 0 having produced none of its declared `output_artifacts` and be
//! recorded `Converged`.
//!
//! That is not hypothetical. The transport writes the whole script to `bash`'s
//! STDIN, so a command that READS stdin consumes the rest of its own script.
//! Measured on the published 1.12.1 binary with a two-line recipe:
//!
//! ```text
//!   command: |
//!     cat > eaten.txt
//!     echo SECOND-LINE-RAN > second.txt
//!   output_artifacts: ["second.txt"]
//!
//!   apply  -> "Apply complete: 1 converged"
//!   eaten.txt contains: echo SECOND-LINE-RAN > second.txt   # line 2, eaten
//!   second.txt         : does not exist
//! ```
//!
//! Line 2 never ran, the declared artifact was never created, and apply called
//! it converged — then said `1 converged` again on every subsequent run,
//! breaking f(f(x)) = f(x) at the apply level. `check` and `plan` both caught
//! it; only `apply` did not.
//!
//! # Why the check belongs here rather than in the transport
//!
//! Fixing the stdin theft (a separate change) removes THIS cause. It does not
//! remove the class: a script can exit 0 without producing its outputs for many
//! reasons — a swallowed error, a wrong path, a tool that fails soft. The
//! release principle is "absence of evidence is not success", and apply was the
//! last read path still exempt from it.
//!
//! # Local only
//!
//! Verification runs on the controller's filesystem, so it applies only to
//! resources targeting a local machine — exactly the rule
//! `core::task::probe::probe_all` already follows. Checking a remote target's
//! artifacts against this host would compare the wrong filesystem, which is a
//! worse failure than not checking.

use super::failure_text;
use crate::core::types::{Machine, Resource, ResourceType, TaskMode};
use crate::transport;

/// Declared `output_artifacts` that do not exist after a successful apply.
///
/// Returns an empty vec when there is nothing to verify: no declared outputs,
/// or a non-local target.
pub(crate) fn missing_outputs(resource: &Resource, machine: &Machine) -> Vec<String> {
    // forjar#495: `machine_is_local` admits a pepita namespace, so a
    // namespaced machine declaring a loopback address had its declared
    // artifacts looked for on THIS host and reported missing. They live inside
    // the namespace. Reporting nothing is what this function already promises
    // for a non-local target: there is nothing HERE to verify.
    if resource.output_artifacts.is_empty() || !crate::transport::controller_answers_for(machine) {
        return Vec::new();
    }
    let base = crate::core::task::probe::probe_base_dir(resource);
    resource
        .output_artifacts
        .iter()
        .filter(|a| !crate::core::task::probe::resolve_under(&base, a).exists())
        .cloned()
        .collect()
}

/// The apply-path entry point: `Some(error)` when a resource that exited 0 did
/// not produce its declared outputs, `None` when there is nothing to answer for.
pub(crate) fn unproduced_outputs_error(resource: &Resource, machine: &Machine) -> Option<String> {
    let missing = missing_outputs(resource, machine);
    if missing.is_empty() {
        None
    } else {
        Some(missing_outputs_error(&missing))
    }
}

/// Human-readable failure for a resource that exited 0 without its outputs.
pub(crate) fn missing_outputs_error(missing: &[String]) -> String {
    format!(
        "command exited 0 but declared output artifact(s) were not produced: {}. \
         The resource is NOT converged — a script can exit 0 without doing its \
         job (a swallowed error, a wrong path, or a command that consumed the \
         rest of the script from stdin).",
        missing.join(", ")
    )
}

/// Run the pre_apply hook; returns error string on failure.
pub(crate) fn run_pre_apply_hook(
    machine: &Machine,
    hook: &str,
    timeout: Option<u64>,
) -> Option<String> {
    run_hook(machine, hook, timeout, "pre_apply")
}

/// Run post_apply hook; returns error string on failure.
pub(crate) fn check_post_hook(
    machine: &Machine,
    hook: &str,
    timeout: Option<u64>,
) -> Option<String> {
    run_hook(machine, hook, timeout, "post_apply")
}

/// THE hook runner. Refs #412: there used to be two — this one and
/// `machine_wave::exec_validated_hook` — so which diagnostics a failing hook
/// produced, and whether it was I8-validated at all, depended on whether the
/// resource landed in a wave of width 1 or width 2. A wide wave also ran
/// `post_apply` through BOTH of them, twice per resource.
///
/// I8 (no raw shell execution) is asserted here for every hook on every width;
/// it was previously asserted only on the wide-wave path.
fn run_hook(machine: &Machine, hook: &str, timeout: Option<u64>, label: &str) -> Option<String> {
    if let Err(e) = crate::core::purifier::validate_script(hook) {
        return Some(format!("{label} hook failed I8 validation: {e}"));
    }
    match transport::exec_script_timeout(machine, hook, timeout) {
        Ok(out) if !out.success() => Some(failure_text::hook_failure(label, &out)),
        Err(e) => Some(failure_text::hook_error(label, &e)),
        _ => None,
    }
}

/// FJ-2732 / PMAT-137: exit 0 is not proof the host reached its declared state.
///
/// `apply` was the only verb that never asked a question. `check_script` has 16
/// call sites and, before this, not one was on the apply path — it was reachable
/// only through opt-in `--refresh`. So "converged" meant
/// `hash(config_now) == hash(config_at_last_apply)`: a statement about the lock
/// file, never about the machine. Whatever proxy a resource author chose became
/// the system's definition of reality, and the lock laundered it into a
/// permanent claim.
///
/// Measured cost of that, 2026-08-19: mount's apply guarded on
/// `mountpoint -q <path>` and `grep -q <path> /etc/fstab`, so changing the
/// declared `source` reported `1 converged` on two hosts that both kept the old
/// share mounted and the old fstab line.
///
/// This is Terraform's `AssertObjectCompatible` in miniature — after apply,
/// core asks the host whether the declared state is actually there, and a
/// resource does not get to answer on its own behalf.
///
/// NOT A COMPLETE FIX, and worth stating so nobody reads its arrival as
/// coverage: this makes `check_script` the permission slip for `Converged`, so
/// a WEAK check makes this a no-op rather than a guard. mount's old
/// `mountpoint -q` check would have passed verification of the wrong share.
/// The checks themselves have to be honest; this only ensures they are ASKED.
///
/// Exit 2 is "not applicable on this host" (FJ-2720) and is not a failure.
/// A transport error is not one either — "I could not look" must not fail a
/// resource that may well be fine, or a briefly unreachable host turns every
/// apply red.
pub fn unverified_after_apply(resource: &Resource, machine: &Machine) -> Option<String> {
    if !verification_enabled() {
        return None;
    }
    verify_against_host(resource, machine)
}

/// Is post-apply verification on?
///
/// `FORJAR_VERIFY=warn` suppresses it entirely. That hatch exists to drain the
/// first backlog of newly-red applies without blocking the fleet — it is not for
/// living in. Terraform's `LegacyTypeSystem` escape hatch outlived a major
/// version and still suppresses this exact bug class, so: **remove this by
/// 2026-10-01**. Kept as a separate function so the policy is greppable and so
/// the substance below stays testable without touching process env (this crate
/// forbids `unsafe`, and `set_var` is unsafe in edition 2024).
pub fn verification_enabled() -> bool {
    std::env::var("FORJAR_VERIFY").as_deref() != Ok("warn")
}

/// Ask the host whether the resource's declared state is actually there.
///
/// Separated from the policy above so tests can drive real host conditions.
pub fn verify_against_host(resource: &Resource, machine: &Machine) -> Option<String> {
    let script = crate::core::codegen::check_script(resource).ok()?;
    match crate::transport::exec_script(machine, &script) {
        Ok(out) if out.success() => None,
        // FJ-2720: not applicable here. Neither converged nor diverged.
        Ok(out) if out.exit_code == 2 => None,
        // Refs #390: this arm reported `out.stdout.trim()` and DESTROYED
        // `out.stderr` — the exact mirror of the defect #390 was filed for, on
        // the branch every `type: task` without a `completion_check` reaches
        // (`resources::task::check_script` falls through to
        // `verdict::always_diverged("task=pending")`). A check that explains
        // itself on stderr — `test: /opt/x: No such file or directory` —
        // reported only `task=pending`. Both streams now, bounded, from the one
        // constructor.
        Ok(out) => {
            let verdict = failure_text::host_verdict(&out);
            Some(match unobservable_task_note(resource) {
                Some(note) => format!("{note}\n{verdict}"),
                None => verdict,
            })
        }
        // Could not observe. Do not invent a verdict in either direction.
        Err(_) => None,
    }
}

/// The check a task runs when nothing observable is declared, named for the
/// operator. Its verdict is `task=pending` by design (absence of evidence is
/// not convergence), but the report used to print that verdict with no words
/// saying WHICH check ran or why it cannot pass.
fn unobservable_task_note(resource: &Resource) -> Option<&'static str> {
    let is_task = matches!(resource.resource_type, ResourceType::Task);
    let service = resource.task_mode.as_ref() == Some(&TaskMode::Service);
    if !is_task
        || service
        || resource.phony
        || resource.completion_check.is_some()
        || !resource.output_artifacts.is_empty()
    {
        return None;
    }
    Some(
        "check ran: always-diverged. This task declares no completion_check and no \
         output_artifacts, so forjar has nothing to observe; add a completion_check \
         that proves the declared state.",
    )
}

/// Every post-apply question, asked in one place.
///
/// `apply` exiting 0 proves a script ran, not that the work happened. Three
/// independent things can still be wrong, and each used to carry its own
/// near-identical failure block in `resource_ops.rs`:
///
///   1. a declared `post_apply` hook rejects the result,
///   2. declared `output_artifacts` were never produced (FJ-2731),
///   3. the HOST does not report the declared state (FJ-2732).
///
/// Returns the first failure, or None when the resource may be recorded
/// converged. Order matters: the cheapest and most specific checks run first,
/// so the error a human sees names the narrowest cause.
pub(crate) fn post_apply_failure(
    resolved: &Resource,
    machine: &Machine,
    timeout_secs: Option<u64>,
) -> Option<String> {
    if let Some(ref post_hook) = resolved.post_apply {
        if let Some(error) = check_post_hook(machine, post_hook, timeout_secs) {
            return Some(error);
        }
    }
    if let Some(error) = unproduced_outputs_error(resolved, machine) {
        return Some(error);
    }
    unverified_after_apply(resolved, machine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_with_no_check_names_the_check_that_ran() {
        let bare = Resource {
            resource_type: ResourceType::Task,
            ..Default::default()
        };
        let note = unobservable_task_note(&bare).expect("names the check");
        assert!(note.contains("always-diverged"), "{note}");
        assert!(note.contains("completion_check"), "{note}");
    }

    #[test]
    fn a_task_with_a_completion_check_gets_no_note() {
        let checked = Resource {
            resource_type: ResourceType::Task,
            completion_check: Some("true".into()),
            ..Default::default()
        };
        assert!(unobservable_task_note(&checked).is_none());
    }

    fn local() -> Machine {
        serde_yaml_ng::from_str("hostname: localhost\naddr: localhost\n").unwrap()
    }
    fn remote() -> Machine {
        serde_yaml_ng::from_str("hostname: far\naddr: 10.9.9.9\n").unwrap()
    }
    /// A kernel namespace, which commonly declares a loopback address while its
    /// files live inside the namespace — the shape forjar#495 is about.
    fn namespace() -> Machine {
        serde_yaml_ng::from_str("hostname: ns\naddr: 127.0.0.1\ntransport: pepita\n").unwrap()
    }
    fn task(dir: &std::path::Path, outs: &[&str]) -> Resource {
        Resource {
            resource_type: ResourceType::Task,
            output_artifacts: outs.iter().map(|s| s.to_string()).collect(),
            working_dir: Some(dir.display().to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn a_missing_declared_artifact_is_reported() {
        let d = tempfile::tempdir().unwrap();
        let r = task(d.path(), &["second.txt"]);
        assert_eq!(
            missing_outputs(&r, &local()),
            vec!["second.txt".to_string()]
        );
    }

    #[test]
    fn a_produced_artifact_is_not_reported() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("second.txt"), "ok").unwrap();
        assert!(missing_outputs(&task(d.path(), &["second.txt"]), &local()).is_empty());
    }

    #[test]
    fn only_the_missing_ones_are_named() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("there.txt"), "ok").unwrap();
        assert_eq!(
            missing_outputs(&task(d.path(), &["there.txt", "gone.txt"]), &local()),
            vec!["gone.txt".to_string()]
        );
    }

    #[test]
    fn a_directory_artifact_counts_as_produced() {
        // Consistent with the staleness probe, which identifies a directory
        // artifact by EXISTENCE — hashing its contents was the v1.11.0
        // idempotency pump.
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("build")).unwrap();
        assert!(missing_outputs(&task(d.path(), &["build"]), &local()).is_empty());
    }

    #[test]
    fn a_resource_declaring_no_outputs_is_not_verified() {
        // Most infra resources declare nothing; they must be unaffected.
        let d = tempfile::tempdir().unwrap();
        assert!(missing_outputs(&task(d.path(), &[]), &local()).is_empty());
    }

    #[test]
    fn a_remote_resource_is_never_verified_against_this_host() {
        // The artifact lives on the far machine. Checking the controller's
        // filesystem would fail every remote task that works perfectly.
        let d = tempfile::tempdir().unwrap();
        assert!(
            missing_outputs(&task(d.path(), &["second.txt"]), &remote()).is_empty(),
            "a remote target must not be judged by this host's filesystem"
        );
    }

    #[test]
    fn the_apply_entry_point_is_silent_when_there_is_nothing_to_answer_for() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("x"), "ok").unwrap();
        assert!(unproduced_outputs_error(&task(d.path(), &["x"]), &local()).is_none());
        assert!(unproduced_outputs_error(&task(d.path(), &[]), &local()).is_none());
        assert!(unproduced_outputs_error(&task(d.path(), &["gone"]), &remote()).is_none());
        assert!(unproduced_outputs_error(&task(d.path(), &["gone"]), &local()).is_some());
    }

    #[test]
    fn the_error_names_the_artifacts_and_the_likely_cause() {
        let e = missing_outputs_error(&["a.txt".into(), "b.txt".into()]);
        assert!(e.contains("a.txt") && e.contains("b.txt"), "{e}");
        assert!(e.contains("NOT converged"), "{e}");
    }

    /// forjar#495: WHOSE FILESYSTEM ANSWERS FOR THIS MACHINE?
    ///
    /// This gate read `machine_is_local`, which excludes a container and not a
    /// pepita namespace. So a namespaced machine declaring a loopback address
    /// was treated as local and its declared artifacts were looked for on THIS
    /// host; they live inside the namespace, so the apply failed with a list of
    /// outputs that exist perfectly well on the target. Same shape as
    /// forjar#485: measure one filesystem, report the answer as another's.
    ///
    /// Reporting nothing for a machine this host cannot answer for is what the
    /// function's own doc already promises, and the two rows that must not move
    /// are checked in the same table so a fix cannot quietly trade one for the
    /// other.
    #[test]
    fn only_a_machine_this_host_answers_for_has_its_artifacts_verified_here() {
        let d = tempfile::tempdir().unwrap();
        let r = task(d.path(), &["absent.txt"]);
        for (machine, expected, why) in [
            (
                local(),
                vec!["absent.txt".to_string()],
                "a local target IS the controller, so a declared artifact that is not here is genuinely missing",
            ),
            (
                remote(),
                Vec::new(),
                "a routable remote was already exempt and stays exempt",
            ),
            (
                namespace(),
                Vec::new(),
                "forjar#495: a namespaced machine's artifacts are inside the namespace, not here, so looking for them on the controller reports a resource that is fine as broken",
            ),
        ] {
            assert_eq!(missing_outputs(&r, &machine), expected, "{why}");
        }
    }

    /// forjar#694: apply's post-apply verification (FJ-2732) asks the host with
    /// the package's check script, which carries the declared `completion_check`.
    /// A failing one must show up here; it is `task=pending` and appears only
    /// when `completion_check` is run, not in any presence assertion.
    #[test]
    fn a_failing_package_completion_check_fails_the_post_apply_verification() {
        for provider in ["apt", "cargo", "uv", "brew"] {
            let r = Resource {
                resource_type: ResourceType::Package,
                provider: Some(provider.to_string()),
                packages: vec!["forjar-no-such-pkg".to_string()],
                completion_check: Some("false".to_string()),
                ..Default::default()
            };
            let got = verify_against_host(&r, &local()).unwrap_or_default();
            assert!(got.contains("task=pending"), "{provider}: {got}");
        }
    }
}
