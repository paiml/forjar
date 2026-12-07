//! W08a (#1658): parse-time validation of a `lambda_function` declaration.
//!
//! A value holding a closed template (`{{ .. }}`) is unknown until resolve time. In names,
//! paths and role ARNs each span is replaced by a short valid stand-in and the literal text
//! around it is kept, so every literal part is still checked. A whole-value template in
//! region, arch or role ARN is replaced with a valid stand-in; partial templates in
//! `lambda_region` validate their literal characters, while `lambda_arch` refuses partial
//! templates because its closed enum (`x86_64` | `arm64`) cannot safely admit arbitrary literals.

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

fn is_whole_template(v: &str) -> bool {
    v.starts_with("{{") && v.ends_with("}}") && stand_in(v, "").is_empty()
}

fn whole(field: &mut Option<String>, standin: &str) {
    if field.as_deref().is_some_and(is_whole_template) {
        *field = Some(standin.into());
    }
}

fn is_valid_partial_region(v: &str) -> bool {
    let probe = stand_in(v, "a");
    !probe.ends_with('-')
        && !probe.contains("--")
        && probe.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && probe
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && probe.split('-').count() <= 4
}

fn region_stand_in(field: &mut Option<String>) {
    whole(field, "us-east-1");
    let partial_ok = field
        .as_deref()
        .is_some_and(|v| stand_in(v, "") != v && is_valid_partial_region(v));
    if partial_ok {
        *field = Some("us-east-1".into());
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
    region_stand_in(&mut s.lambda_region);
    whole(&mut s.lambda_arch, "arm64");
    whole(&mut s.lambda_role, ROLE);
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
