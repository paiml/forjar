//! W05a (FJ-SERVERLESS-001 section 10.1): `iam_role`, one IAM role as declared state.
//!
//! The declaration is validated here; the aws CLI scripts land in W05b. Wildcards are
//! never accepted: no `*` in any action, resource or managed policy ARN.

#[cfg(test)]
mod tests;

use crate::core::types::{IamInlinePolicy, IamSpec, IamStatement, Resource};

/// Role name: 1-64 of `A-Za-z0-9+=,.@_-` (the IAM charset; no quotes, no `*`).
pub(crate) fn is_role_name(n: &str) -> bool {
    (1..=64).contains(&n.len())
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || "+=,.@_-".contains(c))
}

/// Path: `/` or `/segment/…/`, up to 512 chars.
fn is_path(p: &str) -> bool {
    p.starts_with('/')
        && p.ends_with('/')
        && p.len() <= 512
        && p.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/_+=,.@-".contains(c))
}

/// Service principal: `<service>.amazonaws.com`, the service in lowercase `a-z0-9-`.
fn is_principal(p: &str) -> bool {
    p.strip_suffix(".amazonaws.com").is_some_and(|s| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    })
}

/// `service:Action`: a lowercase service and an alphanumeric action, nothing else.
fn is_action(a: &str) -> bool {
    a.split_once(':').is_some_and(|(svc, act)| {
        !svc.is_empty()
            && svc
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            && !act.is_empty()
            && act.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

/// `arn:aws:<service>:<region or empty>:<account>:<resource>`, where the account is
/// empty, the literal `aws` (AWS managed policies), or 12 digits. The `aws` partition
/// only; a `*` anywhere is refused by `spec_of` before this runs.
fn is_arn(a: &str) -> bool {
    let parts: Vec<&str> = a.splitn(6, ':').collect();
    parts.len() == 6
        && parts[0] == "arn"
        && parts[1] == "aws"
        && !parts[2].is_empty()
        && parts[2]
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && parts[3]
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && (parts[4].is_empty()
            || parts[4] == "aws"
            || (parts[4].len() == 12 && parts[4].chars().all(|c| c.is_ascii_digit())))
        && !parts[5].is_empty()
        && parts[5].chars().all(|c| c.is_ascii_graphic())
}

/// Printable ASCII. Quotes and `$` are allowed here; the script generator quotes them.
fn is_printable(s: &str) -> bool {
    s.chars().all(|c| (' '..='~').contains(&c))
}

fn check_policy(p: &IamInlinePolicy) -> Result<(), String> {
    if !is_role_name(&p.name) || p.name.len() > 128 {
        return Err(format!(
            "iam_role: inline policy `{}` is not a valid policy name",
            p.name
        ));
    }
    if p.statements.is_empty() {
        return Err(format!(
            "iam_role: inline policy `{}` has no statements",
            p.name
        ));
    }
    p.statements.iter().try_for_each(check_statement)
}

fn check_statement(st: &IamStatement) -> Result<(), String> {
    if st.effect != "Allow" && st.effect != "Deny" {
        return Err(format!(
            "iam_role: effect `{}` must be Allow or Deny",
            st.effect
        ));
    }
    if st.actions.is_empty() || st.resources.is_empty() {
        return Err("iam_role: a statement needs actions and resources".into());
    }
    if let Some(a) = st.actions.iter().find(|a| !is_action(a)) {
        return Err(format!("iam_role: action `{a}` is not service:Action"));
    }
    if let Some(r) = st.resources.iter().find(|r| !is_arn(r)) {
        return Err(format!("iam_role: resource `{r}` is not an arn:aws ARN"));
    }
    Ok(())
}

/// Validate a declaration. Returns the declaration unchanged when it is valid.
///
/// # Errors
///
/// Returns `Err` for a missing or malformed role name, a missing trust list or a bad
/// principal, a malformed path, description, inline policy, managed policy ARN, session
/// duration or tag, any `*` in an action, resource or ARN, or a state other than
/// `present` or `absent`.
/// Identity fields: role name, state, trust, path and description.
fn check_identity(resource: &Resource) -> Result<(), String> {
    let s = &resource.iam;
    let role = s
        .role
        .as_deref()
        .filter(|r| !r.is_empty())
        .ok_or("iam_role requires `iam_role`")?;
    if !is_role_name(role) {
        return Err(format!("iam_role: `{role}` is not a valid role name"));
    }
    if !matches!(resource.state.as_deref(), None | Some("present" | "absent")) {
        return Err("iam_role: `state` must be present or absent".into());
    }
    if s.trust.is_empty() {
        return Err("iam_role requires `iam_trust` (at least one service principal)".into());
    }
    if let Some(p) = s.trust.iter().find(|p| !is_principal(p)) {
        return Err(format!(
            "iam_role: trust `{p}` is not <service>.amazonaws.com"
        ));
    }
    if s.path.as_deref().is_some_and(|p| !is_path(p)) {
        return Err("iam_role: `iam_path` must be / or /segments/".into());
    }
    if s.description
        .as_deref()
        .is_some_and(|d| d.len() > 1000 || !is_printable(d))
    {
        return Err(
            "iam_role: `iam_description` must be printable ASCII, at most 1000 chars".into(),
        );
    }
    Ok(())
}

/// Grants: no wildcard anywhere, every statement well formed, managed ARNs are IAM policies.
fn check_grants(s: &IamSpec) -> Result<(), String> {
    let all_arns = s
        .inline_policies
        .iter()
        .flat_map(|p| &p.statements)
        .flat_map(|st| st.actions.iter().chain(st.resources.iter()));
    if all_arns
        .chain(s.managed_policy_arns.iter())
        .any(|v| v.contains('*'))
    {
        return Err("iam_role: wildcards are refused; no `*` in actions or resources".into());
    }
    for p in &s.inline_policies {
        check_policy(p)?;
    }
    let is_iam_policy = |a: &str| {
        let parts: Vec<&str> = a.splitn(6, ':').collect();
        is_arn(a) && parts[2] == "iam" && parts[5].starts_with("policy/")
    };
    if let Some(arn) = s.managed_policy_arns.iter().find(|a| !is_iam_policy(a)) {
        return Err(format!(
            "iam_role: managed policy `{arn}` is not an iam policy ARN"
        ));
    }
    Ok(())
}

/// Session length and tags.
fn check_limits(s: &IamSpec) -> Result<(), String> {
    if s.max_session_duration
        .is_some_and(|d| !(3600..=43_200).contains(&d))
    {
        return Err("iam_role: `iam_max_session_duration` must be 3600..=43200 seconds".into());
    }
    if s.tags.len() > 50 {
        return Err("iam_role: at most 50 `iam_tags`".into());
    }
    for (k, v) in &s.tags {
        if k.is_empty() || k.len() > 128 || !is_printable(k) || v.len() > 256 || !is_printable(v) {
            return Err(format!("iam_role: tag `{k}` is not a valid key/value pair"));
        }
    }
    Ok(())
}

/// Validate a declaration. Returns the declaration unchanged when it is valid.
///
/// # Errors
///
/// Returns `Err` for a malformed identity field, a wildcard, a malformed statement or
/// managed policy ARN, a session duration outside 3600..=43200, or a bad tag.
pub fn spec_of(resource: &Resource) -> Result<IamSpec, String> {
    check_identity(resource)?;
    check_grants(&resource.iam)?;
    check_limits(&resource.iam)?;
    Ok(resource.iam.clone())
}
