//! W08a: a `lambda_function` manifest parses, validates and resolves.

use crate::core::parser::{parse_config, validate_config};
use crate::core::types::ResourceType;

const BASE: &str = r#"version: "1.0"
name: t
params: {env: prod, account: "123456789012", level: debug}
machines: {m: {hostname: m, addr: 127.0.0.1}}
resources:
  fn:
    type: lambda_function
    machine: m
"#;

const FIELDS: [(&str, &str); 6] = [
    ("lambda_function", "gh-receiver"),
    ("lambda_region", "us-east-1"),
    ("lambda_arch", "arm64"),
    ("lambda_crate", "crates/receiver"),
    ("lambda_bin", "receiver"),
    ("lambda_role", "arn:aws:iam::123456789012:role/receiver"),
];

/// The minimal declaration with `key` set to `value` (YAML flow syntax).
fn manifest(key: &str, value: &str) -> String {
    let mut out = BASE.to_string();
    for (k, v) in FIELDS.iter().filter(|(k, _)| *k != key) {
        out.push_str(&format!("    {k}: \"{v}\"\n"));
    }
    if !key.is_empty() {
        out.push_str(&format!("    {key}: {value}\n"));
    }
    out
}

fn errors(key: &str, value: &str) -> Vec<String> {
    let config = parse_config(&manifest(key, value)).expect("parses");
    validate_config(&config)
        .into_iter()
        .map(|e| e.message)
        .collect()
}

#[test]
fn a_minimal_manifest_parses_and_validates() {
    let config = parse_config(&manifest("", "")).expect("parses");
    let r = &config.resources["fn"];
    assert_eq!(r.resource_type, ResourceType::LambdaFunction);
    assert_eq!(r.lambda.lambda_bin.as_deref(), Some("receiver"));
    assert!(validate_config(&config).is_empty());
}

#[test]
fn every_bad_literal_is_refused_by_field_name() {
    for (key, value) in [
        ("lambda_function", "'bad name'"),
        ("lambda_region", "useast1"),
        ("lambda_arch", "riscv64"),
        ("lambda_crate", "/abs/path"),
        ("lambda_bin", "'bad bin'"),
        ("lambda_role", "'arn:aws:iam::1:role/x'"),
        ("lambda_memory", "127"),
        ("lambda_timeout", "901"),
        ("lambda_alias", "'12'"),
        ("lambda_env", "{AWS_REGION: x}"),
    ] {
        let got = errors(key, value);
        assert!(got.iter().any(|e| e.contains(key)), "{key}: {got:?}");
    }
}

#[test]
fn templated_values_get_valid_stand_ins() {
    for (key, value) in [
        ("lambda_function", "'gh-{{params.env}}'"),
        ("lambda_region", "'{{params.env}}'"),
        ("lambda_region", "'us-{{params.env}}-1'"),
        ("lambda_region", "'us-{{params.env}}'"),
        ("lambda_arch", "'{{params.env}}'"),
        ("lambda_crate", "'{{params.env}}/receiver'"),
        ("lambda_bin", "'{{params.env}}'"),
        ("lambda_alias", "'{{params.env}}'"),
        ("lambda_role", "'{{params.env}}'"),
        (
            "lambda_role",
            "'arn:aws:iam::{{params.account}}:role/gh-{{params.env}}'",
        ),
        ("lambda_env", "{'{{params.env}}_URL': '{{params.level}}'}"),
    ] {
        let got = errors(key, value);
        assert!(got.is_empty(), "{key} {value}: {got:?}");
    }
}

#[test]
fn literal_text_around_a_template_is_still_checked() {
    for (key, value) in [
        ("lambda_function", "'bad name {{params.env}}'"),
        ("lambda_region", "'bad region; rm -rf / {{params.env}}'"),
        ("lambda_region", "'US-{{params.env}}-1'"),
        ("lambda_region", "'us--{{params.env}}'"),
        ("lambda_region", "'us-{{params.env}}-'"),
        ("lambda_arch", "'riscv64-{{params.env}}'"),
        ("lambda_arch", "'arm64; rm -rf / {{params.env}}'"),
        ("lambda_crate", "'../{{params.env}}'"),
        ("lambda_crate", "'--{{params.env}}'"),
        ("lambda_crate", "'crates/{{params.env}}; rm -rf /'"),
        ("lambda_role", "'arn:aws:iam::{{params.account}}:user/x'"),
        ("lambda_role", "'arn:aws:iam::{{params.account}}:role//x'"),
        ("lambda_env", "{'AWS_{{params.env}}': x}"),
    ] {
        let got = errors(key, value);
        assert!(
            got.iter().any(|e| e.contains(key)),
            "{key} {value}: {got:?}"
        );
    }
}

#[test]
fn runtime_handler_and_tracing_are_not_configurable() {
    use crate::core::parser::check_unknown_fields;
    for key in ["lambda_runtime", "lambda_handler", "lambda_tracing"] {
        let got = check_unknown_fields(&manifest(key, "x"));
        assert!(
            got.iter().any(|e| e.message.contains(key)),
            "{key}: {got:?}"
        );
    }
}

#[test]
fn templates_resolve_in_every_string_field_and_env_entry() {
    let yaml = manifest("lambda_env", "{'{{params.env}}_LEVEL': '{{params.level}}'}")
        .replace("\"gh-receiver\"", "\"gh-{{params.env}}\"");
    let config = parse_config(&yaml).expect("parses");
    let r = crate::core::resolver::resolve_resource_templates(
        &config.resources["fn"],
        &config.params,
        &config.machines,
    )
    .expect("resolves");
    assert_eq!(r.lambda.lambda_function.as_deref(), Some("gh-prod"));
    assert_eq!(r.lambda.lambda_env["prod_LEVEL"], "debug");
}
