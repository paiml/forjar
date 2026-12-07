//! W08d (Refs #1621, Refs #1636): parse-time validation of a `lambda_url` declaration.
//!
//! A value holding a closed template (`{{ .. }}`) is unknown until resolve time. In names
//! and qualifiers each span is replaced by a short valid stand-in so literal characters
//! around it are still validated. Closed enums (`url_auth`, `url_verify`) admit whole-value
//! templates only; post-resolution validation in `core::resolver` and `spec_of` re-checks
//! every resolved value before any script is generated.

use super::*;
use crate::core::types::{validate_lambda_url_spec, VERIFY_GITHUB_HMAC_SHA256};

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

pub(super) fn validate_lambda_url(
    id: &str,
    resource: &Resource,
    errors: &mut Vec<ValidationError>,
) {
    let mut s = resource.lambda_url.clone();
    spans(&mut s.url_function, "x");
    spans(&mut s.url_qualifier, "x");
    region_stand_in(&mut s.url_region);
    whole(&mut s.url_auth, "AWS_IAM");
    whole(&mut s.url_verify, VERIFY_GITHUB_HMAC_SHA256);
    if let Err(e) = validate_lambda_url_spec(&s) {
        errors.push(ValidationError {
            message: format!("resource '{id}' (lambda_url): {e}"),
        });
    }
    match resource.state.as_deref() {
        None | Some("present" | "absent") => {}
        Some(other) => errors.push(ValidationError {
            message: format!(
                "resource '{id}' (lambda_url): state '{other}' is not present or absent"
            ),
        }),
    }
}

#[cfg(test)]
mod tests {
    use crate::core::parser::{parse_config, validate_config};

    fn parse_and_validate(body: &str) -> Vec<String> {
        let yaml = format!(
            "version: '1.0'\nname: t\nmachines:\n  m:\n    hostname: m\n    addr: 127.0.0.1\nresources:\n  u:\n    type: lambda_url\n    machine: m\n{body}"
        );
        let cfg = parse_config(&yaml).expect("yaml parses");
        validate_config(&cfg)
            .into_iter()
            .map(|e| e.message)
            .collect()
    }

    #[test]
    fn valid_iam_and_verified_none_pass() {
        let iam = "    url_function: gh-webhook-receiver\n    url_region: us-east-1\n    url_auth: AWS_IAM\n    url_qualifier: live\n";
        assert!(parse_and_validate(iam).is_empty());

        let pub_ok = "    url_function: gh-webhook-receiver\n    url_region: us-east-1\n    url_auth: none\n    url_verify: github_hmac_sha256\n    url_qualifier: live\n";
        assert!(parse_and_validate(pub_ok).is_empty());
    }

    #[test]
    fn none_without_verify_fails_parse_validation_n01() {
        let bad = "    url_function: gh-webhook-receiver\n    url_region: us-east-1\n    url_auth: NONE\n";
        let errs = parse_and_validate(bad);
        assert!(
            errs.iter().any(|e| e.contains("N01")),
            "expected N01 error, got {errs:?}"
        );
    }

    #[test]
    fn templated_fields_pass_and_bad_literals_fail() {
        let good = "    url_function: '{{params.fn}}-prod'\n    url_region: '{{params.region}}'\n    url_auth: '{{params.auth}}'\n    url_qualifier: '{{params.alias}}'\n";
        assert!(parse_and_validate(good).is_empty());

        let bad_lit = "    url_function: '../{{params.fn}}'\n    url_region: us-east-1\n";
        let errs = parse_and_validate(bad_lit);
        assert!(errs.iter().any(|e| e.contains("url_function")), "{errs:?}");
    }

    #[test]
    fn invalid_state_is_rejected() {
        let bad = "    url_function: fn1\n    url_region: us-east-1\n    state: running\n";
        let errs = parse_and_validate(bad);
        assert!(
            errs.iter().any(|e| e.contains("state 'running'")),
            "{errs:?}"
        );
    }
}
