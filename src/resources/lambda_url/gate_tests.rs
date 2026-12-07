//! Generated `lambda_url` scripts must pass the I8 gate (`strip_data_payloads` +
//! `purifier::validate_script`) exactly as the transport executes them.

use super::*;
use crate::core::types::{LambdaUrlSpec, ResourceType, VERIFY_GITHUB_HMAC_SHA256};

fn gate(script: &str) -> Result<(), String> {
    crate::core::purifier::validate_script(&crate::transport::strip_data_payloads(script))
}

fn make_resource(
    function: &str,
    auth: &str,
    verify: Option<&str>,
    qualifier: Option<&str>,
    state: Option<&str>,
) -> Resource {
    Resource {
        resource_type: ResourceType::LambdaUrl,
        state: state.map(Into::into),
        lambda_url: LambdaUrlSpec {
            url_function: Some(function.into()),
            url_region: Some("us-east-1".into()),
            url_auth: Some(auth.into()),
            url_verify: verify.map(Into::into),
            url_qualifier: qualifier.map(Into::into),
        },
        ..Default::default()
    }
}

fn assert_all_phases_pass(r: &Resource, label: &str) {
    for (phase, script) in [
        ("check", check_script(r)),
        ("state_query", state_query_script(r)),
        ("apply", apply_script(r)),
    ] {
        let verdict = gate(&script);
        assert!(
            verdict.is_ok(),
            "{label} ({phase}) failed I8 gate: {verdict:?}\n{script}"
        );
    }
}

#[test]
fn iam_and_verified_none_present_and_absent_pass_the_i8_gate() {
    let cases = [
        (
            "iam-present",
            make_resource("gh-webhook-receiver", "AWS_IAM", None, Some("live"), None),
        ),
        (
            "iam-no-qualifier",
            make_resource(
                "gh-webhook-receiver",
                "AWS_IAM",
                None,
                None,
                Some("present"),
            ),
        ),
        (
            "none-verified",
            make_resource(
                "gh-webhook-receiver",
                "NONE",
                Some(VERIFY_GITHUB_HMAC_SHA256),
                Some("live"),
                Some("present"),
            ),
        ),
        (
            "absent",
            make_resource(
                "gh-webhook-receiver",
                "AWS_IAM",
                None,
                Some("live"),
                Some("absent"),
            ),
        ),
    ];
    for (label, r) in cases {
        spec_of(&r).expect("valid spec");
        assert_all_phases_pass(&r, label);
    }
}

/// The line-scoped I8 linter treats words like `user`, `file`, `dir`, `name`, `input`,
/// or `path` as taint signals when they share a line with file commands (`cat`, `rm`).
#[test]
fn lint_hostile_declared_names_do_not_trip_the_i8_gate() {
    let r = make_resource(
        "user-file-dir-name",
        "NONE",
        Some(VERIFY_GITHUB_HMAC_SHA256),
        Some("input-dir-path-alias"),
        Some("present"),
    );
    spec_of(&r).expect("valid spec");
    assert_all_phases_pass(&r, "lint-hostile");
}

#[test]
fn refused_invalid_declaration_also_passes_the_i8_gate() {
    let r = make_resource("gh-webhook-receiver", "NONE", None, Some("live"), None);
    assert!(spec_of(&r).is_err());
    assert_all_phases_pass(&r, "n01-refusal");
}
