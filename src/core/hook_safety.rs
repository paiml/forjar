//! The commands a config hands to a shell directly: hooks and check blocks.
//!
//! A generated script is checked against I8 (bashrs) at the transport. The
//! commands under `policy:` never reach a transport: forjar runs them on the
//! operator's machine with `sh -c`. They used to run with no check at all, so
//! `curl … | sh` was refused on a resource and executed under `policy:`.
//!
//! One list of commands and one verdict live here. `apply` asks before it
//! changes anything, the runner asks again on the text it is about to execute,
//! and `validate` and `lint` report the same answer.

use crate::core::error::{ForjarError, I8_VALIDATION_MARKER};
use crate::core::purifier::{resources_for_lint, validate_script};
use crate::core::types::ForjarConfig;

/// Template variables forjar fills in when a notify command runs, each with the
/// shape of the value it receives. Judged unexpanded, `{{` is brace syntax.
const NOTIFY_VARS: [(&str, &str); 5] = [
    ("{{machine}}", "machine"),
    ("{{converged}}", "0"),
    ("{{unchanged}}", "0"),
    ("{{failed}}", "0"),
    ("{{drift_count}}", "0"),
];

/// Every command under `policy:` with the key that declares it.
fn policy_commands(config: &ForjarConfig) -> Vec<(&'static str, String)> {
    let policy = &config.policy;
    let notify = |cmd: &Option<String>| {
        cmd.as_ref().map(|c| {
            NOTIFY_VARS
                .iter()
                .fold(c.clone(), |text, (var, value)| text.replace(var, value))
        })
    };
    [
        ("policy.pre_apply", policy.pre_apply.clone()),
        ("policy.post_apply", policy.post_apply.clone()),
        (
            "policy.notify.on_success",
            notify(&policy.notify.on_success),
        ),
        (
            "policy.notify.on_failure",
            notify(&policy.notify.on_failure),
        ),
        ("policy.notify.on_drift", notify(&policy.notify.on_drift)),
    ]
    .into_iter()
    .filter_map(|(key, cmd)| cmd.map(|c| (key, c)))
    .collect()
}

/// I8 findings for the commands under `policy:`, one `key: reason` per command.
pub fn policy_hook_errors(config: &ForjarConfig) -> Vec<String> {
    policy_commands(config)
        .into_iter()
        .filter_map(|(key, cmd)| validate_script(&cmd).err().map(|e| format!("{key}: {e}")))
        .collect()
}

/// Take each notify command that fails I8 out of `config`, and say why (#2488).
/// For a repair nobody started by hand: the command does not run, the repair does.
pub fn drop_unsafe_notify(config: &mut ForjarConfig) -> Vec<String> {
    let errors = policy_hook_errors(config);
    let notify = &mut config.policy.notify;
    let slots = [
        ("policy.notify.on_success: ", &mut notify.on_success),
        ("policy.notify.on_failure: ", &mut notify.on_failure),
        ("policy.notify.on_drift: ", &mut notify.on_drift),
    ];
    let mut dropped = Vec::new();
    for (key, slot) in slots {
        if let Some(error) = errors.iter().find(|e| e.starts_with(key)) {
            *slot = None;
            dropped.push(error.clone());
        }
    }
    dropped
}

/// Every hook and check block `apply` would refuse, as `(resource, reason)`.
/// The resource is empty for a command that belongs to the whole config.
pub fn hook_findings(config: &ForjarConfig) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (id, r) in resources_for_lint(config) {
        for (kind, hook) in [("pre_apply", &r.pre_apply), ("post_apply", &r.post_apply)] {
            if let Some(Err(e)) = hook.as_deref().map(validate_script) {
                out.push((id.clone(), format!("{kind}: {e}")));
            }
        }
    }
    out.extend(policy_hook_errors(config).into_iter().map(whole_config));
    for (name, check) in &config.checks {
        if let Err((e, _)) = crate::transport::validate_i8(&check.command) {
            out.push(whole_config(format!("checks.{name}: {e}")));
        }
    }
    out
}

fn whole_config(reason: String) -> (String, String) {
    (String::new(), reason)
}

/// Refuse an apply whose config declares a policy command that fails I8.
pub fn refuse_unsafe_policy_hooks(config: &ForjarConfig) -> Result<(), ForjarError> {
    let errors = policy_hook_errors(config);
    if errors.is_empty() {
        return Ok(());
    }
    Err(refusal(&errors.join("\n")))
}

/// Refuse the exact text a hook runner is about to give to `sh -c`.
pub fn refuse_unsafe_command(label: &str, command: &str) -> Result<(), ForjarError> {
    validate_script(command).map_err(|e| refusal(&format!("{label} hook: {e}")))
}

fn refusal(detail: &str) -> ForjarError {
    ForjarError::validation(format!("{I8_VALIDATION_MARKER}: {detail}"))
}

#[cfg(test)]
#[path = "tests_hook_safety.rs"]
mod tests_hook_safety;
