//! W08a (#1658): parse-time validation of a `lambda_function` declaration.
//!
//! A value holding a closed template (`{{ .. }}`) is unknown until resolve time. In names,
//! paths and role ARNs each span is replaced by a short valid stand-in and the literal text
//! around it is kept, so every literal part is still checked. A region or arch holding a
//! template is replaced whole, as is a role ARN that is one single template.

use super::*;
use crate::core::types::validate_lambda_spec;

const ROLE: &str = "arn:aws:iam::123456789012:role/x";

/// Replace each closed `{{ .. }}` span by `standin`. An unclosed `{{` stays as written.
fn stand_in(v: &str, standin: &str) -> String {
    let mut out = String::new();
    let mut rest = v;
    while let Some((head, tail)) = rest.split_once("{{") {
        let Some((_, after)) = tail.split_once("}}") else {
            break;
        };
        out.push_str(head);
        out.push_str(standin);
        rest = after;
    }
    out.push_str(rest);
    out
}

fn spans(field: &mut Option<String>, standin: &str) {
    *field = field.as_deref().map(|v| stand_in(v, standin));
}

fn whole(field: &mut Option<String>, standin: &str) {
    if field.as_deref().is_some_and(|v| stand_in(v, "") != v) {
        *field = Some(standin.into());
    }
}

pub(super) fn validate_lambda_function(
    id: &str,
    resource: &Resource,
    errors: &mut Vec<ValidationError>,
) {
    let mut s = resource.lambda.clone();
    spans(&mut s.lambda_function, "x");
    spans(&mut s.lambda_crate, "x");
    spans(&mut s.lambda_bin, "x");
    spans(&mut s.lambda_alias, "x");
    whole(&mut s.lambda_region, "us-east-1");
    whole(&mut s.lambda_arch, "arm64");
    if s.lambda_role
        .as_deref()
        .is_some_and(|v| v.starts_with("{{") && stand_in(v, "").is_empty())
    {
        s.lambda_role = Some(ROLE.into());
    }
    // Twelve digits are valid both as the account and inside the role name.
    spans(&mut s.lambda_role, "123456789012");
    s.lambda_env = s
        .lambda_env
        .iter()
        .map(|(k, v)| (stand_in(k, "X"), v.clone()))
        .collect();
    if let Err(e) = validate_lambda_spec(&s) {
        errors.push(ValidationError {
            message: format!("resource '{id}' (lambda_function): {e}"),
        });
    }
}

#[cfg(test)]
mod tests;
