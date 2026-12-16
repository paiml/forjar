//! FJ-CODEBUILD-001 row 1b: parse-time validation of an `iam_role` declaration.
//!
//! Section 3 rules (1)-(3) (no wildcard, exact ARNs, the declared account) and the
//! section 2 refusals (template markers, target, `state: absent`, `sudo: true`).

use super::*;
use crate::core::error::ForjarError;

/// Config-level `iam_role` rules: one role name per account, and the control-node
/// placement. Each refusal is pushed as a `ValidationError` with its reason.
pub(super) fn validate_iam_role_config(config: &ForjarConfig, errors: &mut Vec<ValidationError>) {
    let mut declared: Vec<(&str, &str)> = Vec::new();
    for (id, resource) in &config.resources {
        if resource.resource_type != ResourceType::IamRole {
            continue;
        }
        let name = resource.cloud.iam.role.as_deref().unwrap_or("");
        let account = resource.cloud.aws.aws_account.as_deref().unwrap_or("");
        if declared.contains(&(name, account)) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (iam_role): role '{name}' is declared twice in account {account}"
                ),
            });
        }
        declared.push((name, account));
        if let Some(reason) = control_node_refusal(config, resource) {
            errors.push(ValidationError {
                message: format!("resource '{id}' (iam_role): {reason}"),
            });
        }
    }
}

/// The control-node rule: every machine of the resource is `localhost`, at
/// `127.0.0.1`, over no container or pepita transport.
fn control_node_refusal(config: &ForjarConfig, resource: &Resource) -> Option<String> {
    resource.machine.iter().find_map(|name| {
        (!is_control_node(config, name)).then(|| {
            format!("machine '{name}' is not the control node; iam_role runs on localhost at 127.0.0.1 only")
        })
    })
}

fn is_control_node(config: &ForjarConfig, name: &str) -> bool {
    name == "localhost"
        && config.machines.get(name).is_some_and(|m| {
            m.addr == "127.0.0.1" && !m.is_container_transport() && !m.is_pepita_transport()
        })
}

/// Validate one `iam_role` resource. The first refusal is returned with its reason.
pub(super) fn validate_iam_role_resource(id: &str, resource: &Resource) -> Result<(), ForjarError> {
    match refusal_reason(resource) {
        None => Ok(()),
        Some(reason) => Err(ForjarError::validation(format!(
            "validation error: resource '{id}' (iam_role): {reason}"
        ))),
    }
}

/// The first refusal reason, in the order the spec lists them. `None` when the resource is valid.
fn refusal_reason(resource: &Resource) -> Option<String> {
    host_refusal(resource)
        .or_else(|| template_refusal(resource))
        .or_else(|| role_refusal(resource))
        .or_else(|| trust_refusal(resource))
        .or_else(|| inline_policy_refusal(resource))
}

/// The target and lifecycle fields: a multi-machine target, `state: absent`, `sudo: true`.
fn host_refusal(resource: &Resource) -> Option<String> {
    if matches!(resource.machine, MachineTarget::Multiple(_)) {
        Some("a multi-machine target is refused; the control node only".into())
    } else if resource.state.as_deref() == Some("absent") {
        Some("state: absent is refused; iam_role has no delete in v1".into())
    } else if resource.sudo {
        Some("sudo: true is refused; aws would use root's profile".into())
    } else {
        None
    }
}

/// A `{{` template marker in the account field or in any IAM string field.
fn template_refusal(resource: &Resource) -> Option<String> {
    let marked = template_texts(resource).iter().any(|t| t.contains("{{"));
    marked.then(|| "a template marker ({{) is refused in an iam_role field".into())
}

/// Every string the template scan covers, in the order the spec lists them.
fn template_texts(resource: &Resource) -> Vec<&str> {
    let spec = &resource.cloud.iam;
    let mut texts: Vec<&str> = resource
        .cloud
        .aws
        .aws_account
        .iter()
        .map(String::as_str)
        .collect();
    texts.extend(spec.role.iter().map(String::as_str));
    texts.extend(spec.path.iter().map(String::as_str));
    texts.extend(spec.description.iter().map(String::as_str));
    texts.extend(spec.trust.iter().map(String::as_str));
    for (k, v) in &spec.tags {
        texts.extend([k.as_str(), v.as_str()]);
    }
    for p in &spec.inline_policies {
        texts.push(&p.name);
        for s in &p.statements {
            texts.push(&s.effect);
            texts.extend(s.actions.iter().chain(&s.resources).map(String::as_str));
        }
    }
    texts
}

/// The role name, path, session length and managed-policy list.
fn role_refusal(resource: &Resource) -> Option<String> {
    role_name_refusal(resource)
        .or_else(|| path_refusal(resource))
        .or_else(|| session_refusal(resource))
        .or_else(|| managed_refusal(resource))
}

fn role_name_refusal(resource: &Resource) -> Option<String> {
    let name = resource.cloud.iam.role.as_deref().unwrap_or("");
    name.is_empty()
        .then(|| "iam_role: the role name is required".into())
}

fn path_refusal(resource: &Resource) -> Option<String> {
    let path = resource.cloud.iam.path.as_deref()?;
    (!path_is_valid(path)).then(|| format!("iam_path '{path}' must be / or /segment/"))
}

/// `/`, or one leading and one trailing slash around a single non-empty segment.
fn path_is_valid(path: &str) -> bool {
    let inner = path.get(1..path.len().saturating_sub(1)).unwrap_or("");
    path == "/"
        || (path.starts_with('/') && path.ends_with('/') && path.len() > 2 && !inner.contains('/'))
}

fn session_refusal(resource: &Resource) -> Option<String> {
    let secs = resource.cloud.iam.max_session_duration?;
    (!(3600..=43200).contains(&secs))
        .then(|| format!("iam_max_session_duration {secs} is outside 3600..=43200"))
}

fn managed_refusal(resource: &Resource) -> Option<String> {
    (!resource.cloud.iam.managed_policy_arns.is_empty())
        .then(|| "iam_managed_policy_arns must be empty in v1 (no managed policy is read)".into())
}

/// Every trust entry is a service principal.
fn trust_refusal(resource: &Resource) -> Option<String> {
    resource
        .cloud
        .iam
        .trust
        .iter()
        .find(|entry| !is_service_principal(entry.as_str()))
        .map(|entry| {
            format!("iam_trust entry '{entry}' is not a service principal (name.amazonaws.com)")
        })
}

/// `name.amazonaws.com` with a non-empty name and no wildcard.
fn is_service_principal(entry: &str) -> bool {
    const SUFFIX: &str = ".amazonaws.com";
    entry.ends_with(SUFFIX) && entry.len() > SUFFIX.len() && !entry.contains('*')
}

/// Every inline policy is named, and each of its statements passes [`statement_refusal`].
fn inline_policy_refusal(resource: &Resource) -> Option<String> {
    let account = resource.cloud.aws.aws_account.as_deref().unwrap_or("");
    resource
        .cloud
        .iam
        .inline_policies
        .iter()
        .find_map(|policy| {
            if policy.name.is_empty() {
                return Some("every inline policy must be named".into());
            }
            policy
                .statements
                .iter()
                .find_map(|s| statement_refusal(&s.effect, &s.actions, &s.resources, account))
        })
}

/// One statement: the effect is `Allow` or `Deny`, then its actions, then its resources.
fn statement_refusal(
    effect: &str,
    actions: &[String],
    resources: &[String],
    account: &str,
) -> Option<String> {
    if effect != "Allow" && effect != "Deny" {
        return Some(format!("statement effect '{effect}' must be Allow or Deny"));
    }
    actions
        .iter()
        .map(String::as_str)
        .find_map(check_action)
        .or_else(|| {
            resources
                .iter()
                .find_map(|arn| check_arn(arn.as_str(), account))
        })
}

/// Rule (1): `service:Action`, no wildcard. Returns the refusal reason, if any.
fn check_action(action: &str) -> Option<String> {
    if action.contains('*') || action.contains('?') {
        return Some(format!(
            "action '{action}' has a wildcard; no * is allowed in an action"
        ));
    }
    match action.split_once(':') {
        Some((svc, name)) if !svc.is_empty() && !name.is_empty() => None,
        _ => Some(format!("action '{action}' must be service:Action")),
    }
}

/// Rules (2) and (3): an exact ARN in the declared account, with no wildcard
/// character. Returns the refusal reason, if any.
fn check_arn(arn: &str, account: &str) -> Option<String> {
    if arn.contains('*') || arn.contains('?') {
        return Some(format!(
            "resource '{arn}' has a wildcard; only exact ARNs are allowed"
        ));
    }
    let parts: Vec<&str> = arn.splitn(6, ':').collect();
    if parts.len() != 6 || parts[0] != "arn" {
        return Some(format!("resource '{arn}' is not an ARN"));
    }
    if parts[4].is_empty() {
        return Some(format!("resource '{arn}' has an empty account field"));
    }
    if parts[4] != account {
        return Some(format!(
            "resource '{arn}' names account {}, not aws_account {account}",
            parts[4]
        ));
    }
    None
}
