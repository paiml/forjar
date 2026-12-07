//! The generated `lambda_function` scripts must pass the I8 gate (`strip_data_payloads` +
//! `purifier::validate_script`) exactly as the transport executes it. Fake-CLI tests execute
//! `sh -c` directly and never run the gate.

use super::*;
use crate::core::types::{LambdaSpec, ResourceType};

fn gate(script: &str) -> Result<(), String> {
    crate::core::purifier::validate_script(&crate::transport::strip_data_payloads(script))
}

fn make_resource(
    function: &str,
    arch: &str,
    crate_path: &str,
    bin: &str,
    role: &str,
    alias: Option<&str>,
) -> Resource {
    let mut r = Resource {
        resource_type: ResourceType::LambdaFunction,
        lambda: LambdaSpec {
            lambda_function: Some(function.into()),
            lambda_region: Some("us-east-1".into()),
            lambda_arch: Some(arch.into()),
            lambda_crate: Some(crate_path.into()),
            lambda_bin: Some(bin.into()),
            lambda_role: Some(role.into()),
            lambda_memory: Some(256),
            lambda_timeout: Some(15),
            lambda_alias: alias.map(Into::into),
            ..Default::default()
        },
        ..Default::default()
    };
    r.lambda
        .lambda_env
        .insert("LOG_LEVEL".into(), "info".into());
    r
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
fn arm64_and_x86_64_declarations_pass_the_i8_gate() {
    for arch in ["arm64", "x86_64"] {
        let r = make_resource(
            "gh-webhook-receiver",
            arch,
            "crates/receiver",
            "receiver",
            "arn:aws:iam::123456789012:role/service/receiver",
            Some("live"),
        );
        spec_of(&r).expect("valid spec");
        assert_all_phases_pass(&r, arch);
    }
}

/// The line-scoped I8 linter treats words like `user`, `file`, `dir`, `name`, `input`,
/// or `path` as taint signals when they share a line with file commands (`cat`, `rm`).
#[test]
fn lint_hostile_declared_names_do_not_trip_the_i8_gate() {
    let r = make_resource(
        "user-file-dir-name",
        "arm64",
        "input/dir-path/user-name",
        "file-input-bin",
        "arn:aws:iam::123456789012:role/dir/user-file-path-name",
        Some("input-dir-alias"),
    );
    spec_of(&r).expect("valid spec");
    assert_all_phases_pass(&r, "lint-hostile");
}

#[test]
fn refused_invalid_declaration_also_passes_the_i8_gate() {
    let mut r = Resource {
        resource_type: ResourceType::LambdaFunction,
        ..Default::default()
    };
    r.lambda.lambda_crate = Some("../etc; id".into());
    assert!(spec_of(&r).is_err());
    assert_all_phases_pass(&r, "invalid-refusal");
}

#[test]
fn absent_state_and_hostile_env_values_pass_the_i8_gate() {
    let mut absent = make_resource(
        "user-file-dir-name",
        "arm64",
        "crates/receiver",
        "receiver",
        "arn:aws:iam::123456789012:role/service/receiver",
        Some("live"),
    );
    absent.state = Some("absent".into());
    spec_of(&absent).expect("valid absent");
    assert_all_phases_pass(&absent, "absent");

    let mut hostile_env = make_resource(
        "gh-webhook-receiver",
        "x86_64",
        "crates/receiver",
        "receiver",
        "arn:aws:iam::123456789012:role/service/receiver",
        Some("live"),
    );
    hostile_env.lambda.lambda_env.insert(
        "USER_FILE_DIR".into(),
        "name/path/input; 'quoted' \"dq\" $(echo PWNED)".into(),
    );
    hostile_env
        .lambda
        .lambda_env
        .insert("PLAIN_TOKEN".into(), "a=b&c=d 123".into());
    spec_of(&hostile_env).expect("valid hostile env");
    assert_all_phases_pass(&hostile_env, "hostile-env");
}
