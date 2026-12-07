//! FJ-SERVERLESS-001 W01d: a config using all five neutral types parses and
//! validates, misspelt or misplaced neutral keys are refused by name, and
//! codegen refuses unimplemented neutral types by row.

use super::known_fields::RESOURCE_FIELDS;
use super::neutral_validate::validate_neutral_resource;
use super::{check_unknown_fields, check_unknown_recipe_fields, parse_config, validate_config};
use crate::core::codegen::{apply_script, check_script, state_query_script};
use crate::core::types::neutral_types::{
    is_neutral_key, FnEndpoint, FunctionSpec, IdentityGrant, LogSinkSpec, QueueSpec,
    ServiceIdentitySpec, WfRoute, WorkflowSpec, NEUTRAL_KEY_PREFIXES,
};
use crate::core::types::{Resource, ResourceType};
use std::collections::{BTreeMap, BTreeSet};

const SAMPLE: &str = r#"
version: "1.0"
name: webhook-pipeline
resources:
  receiver:
    type: function
    provider: aws
    machine: localhost
    fn_name: gh-webhook-receiver
    fn_crate: examples/webhook-pipeline
    fn_binary: /var/forjar/artifacts/receiver-x86_64
    fn_arch: x86_64
    fn_memory_mb: 256
    fn_timeout_s: 5
    fn_identity: receiver-id
    fn_log_sink: receiver-logs
    fn_tracing: true
    fn_collector: sidecar
    fn_release_channel: live
    fn_keep_revisions: 5
    fn_max_concurrency: 10
    fn_env:
      ROUTER_REF: "{{ref.router.channel}}"
    fn_endpoint:
      public: true
      verify: github_hmac_sha256
      verify_secret: fleet/gh-webhook-secret
      max_body_kb: 512
    fn_envelope: trimmed
  agents-dlq:
    type: queue
    provider: aws
    machine: localhost
    queue_name: gh-agents-dlq
    queue_ordered: true
    queue_encrypted: true
    queue_retention_s: 1209600
    queue_is_dead_letter: true
  agents:
    type: queue
    provider: aws
    machine: localhost
    queue_name: gh-agents
    queue_ordered: true
    queue_dedup: message_id
    queue_ack_timeout_s: 180
    queue_consumer_timeout_s: 30
    queue_long_poll_s: 20
    queue_retention_s: 345600
    queue_encrypted: true
    queue_dead_letter: agents-dlq
    queue_max_deliveries: 5
  router:
    type: workflow
    provider: aws
    machine: localhost
    wf_name: gh-webhook-router
    wf_class: durable
    wf_identity: receiver-id
    wf_log_sink: receiver-logs
    wf_tracing: true
    wf_release_channel: live
    wf_routes:
      - {consumer: agents, queue: agents, dead_letter: agents-dlq, order_by: "repository#pr_number", order_by_fallback: repository, events: [pull_request]}
    wf_start_at: route
    wf_steps:
      route:
        succeed: true
  receiver-id:
    type: service_identity
    provider: aws
    machine: localhost
    identity_name: gh-webhook-receiver
    identity_for: function
    identity_grants:
      - {to: router, verbs: [start]}
      - {to: receiver-logs, verbs: [write]}
  receiver-logs:
    type: log_sink
    provider: aws
    machine: localhost
    log_name: gh-webhook-receiver
    log_retention_days: 30
"#;

fn with_resource(extra: &str) -> String {
    format!("version: \"1.0\"\nname: t\nresources:\n  r:\n    machine: localhost\n{extra}")
}

#[test]
fn sample_with_all_five_neutral_types_parses_and_validates() {
    let config = parse_config(SAMPLE).expect("sample parses");
    assert_eq!(config.resources.len(), 6);
    let unknown_errors = check_unknown_fields(SAMPLE);
    assert!(
        unknown_errors.is_empty(),
        "unexpected unknown-field errors: {:?}",
        unknown_errors
            .iter()
            .map(|e| &e.message)
            .collect::<Vec<_>>()
    );
    let val_errors = validate_config(&config);
    assert!(
        val_errors.is_empty(),
        "unexpected validation errors: {:?}",
        val_errors.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
}

#[test]
fn misspelt_neutral_key_is_refused() {
    for (rt, bad_key) in [
        ("function", "fn_memroy_mb: 256"),
        ("queue", "queue_ordred: true"),
        ("workflow", "wf_clas: durable"),
        ("service_identity", "identity_form: function"),
        ("log_sink", "log_retention: 30"),
    ] {
        let key_name = bad_key.split(':').next().expect("colon in fixture");
        let yaml = with_resource(&format!("    type: {rt}\n    {bad_key}\n"));
        let errors = check_unknown_fields(&yaml);
        assert!(
            errors.iter().any(|e| e.message.contains(key_name)),
            "expected '{key_name}' error for {rt}, got: {:?}",
            errors.iter().map(|e| &e.message).collect::<Vec<_>>()
        );
    }
}

#[test]
fn misspelt_nested_neutral_key_is_refused() {
    let cases = [
        (
            "function",
            "    fn_endpoint:\n      public: true\n      bogus_ep: 1\n",
            "bogus_ep",
        ),
        (
            "workflow",
            "    wf_routes:\n      - {consumer: a, queue: q, dead_letter: d, bogus_rt: 1}\n",
            "bogus_rt",
        ),
        (
            "service_identity",
            "    identity_grants:\n      - {to: router, verb: [start]}\n",
            "verb",
        ),
    ];
    for (rt, body, bad) in cases {
        let yaml = with_resource(&format!("    type: {rt}\n{body}"));
        let errors = check_unknown_fields(&yaml);
        assert!(
            errors.iter().any(|e| e.message.contains(bad)),
            "expected nested key '{bad}' error for {rt}, got: {:?}",
            errors.iter().map(|e| &e.message).collect::<Vec<_>>()
        );
    }
}

#[test]
fn wrong_value_type_on_neutral_key_is_refused() {
    let yaml = with_resource("    type: function\n    fn_memory_mb: not-a-number\n");
    let errors = check_unknown_fields(&yaml);
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("resource 'r' (function)")),
        "expected type error for fn_memory_mb, got: {:?}",
        errors.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
}

#[test]
fn key_of_another_neutral_type_is_refused() {
    let yaml = with_resource("    type: function\n    queue_name: q\n");
    let errors = check_unknown_fields(&yaml);
    assert!(
        errors.iter().any(|e| e.message.contains("queue_name")),
        "{:?}",
        errors.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
}

#[test]
fn neutral_key_on_non_neutral_type_is_refused() {
    let yaml = with_resource("    type: file\n    path: /tmp/x\n    log_name: x\n");
    let errors = check_unknown_fields(&yaml);
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("only valid on neutral types")),
        "{:?}",
        errors.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
}

#[test]
fn neutral_key_misplaced_in_recipe_is_refused() {
    let yaml = r#"
recipe:
  name: bad-recipe
  version: "1.0"
resources:
  f:
    type: file
    path: /tmp/x
    fn_name: wrong
"#;
    let errors = check_unknown_recipe_fields(yaml);
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("only valid on neutral types")),
        "{:?}",
        errors.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
}

#[test]
fn neutral_types_refused_in_codegen_by_row() {
    let cases = [
        (ResourceType::Function, "W08"),
        (ResourceType::Queue, "W04"),
        (ResourceType::Workflow, "W14"),
        (ResourceType::ServiceIdentity, "W05"),
        (ResourceType::LogSink, "W04"),
    ];
    for (rt, expected_row) in cases {
        let r = Resource {
            resource_type: rt.clone(),
            ..Default::default()
        };
        for (op, res) in [
            ("check", check_script(&r)),
            ("apply", apply_script(&r)),
            ("state_query", state_query_script(&r)),
        ] {
            let err = res.expect_err(&format!("{op} must refuse neutral type {rt}"));
            assert!(
                err.contains(expected_row) && err.contains(&rt.to_string()),
                "{op}({rt}) error did not name {expected_row}: {err}"
            );
        }
    }
}

fn mapping_keys<T: serde::Serialize>(spec: &T) -> BTreeSet<String> {
    let val = serde_yaml_ng::to_value(spec).expect("spec serializes");
    let serde_yaml_ng::Value::Mapping(map) = val else {
        panic!("spec must serialize to a YAML mapping");
    };
    map.keys()
        .map(|k| k.as_str().expect("string key").to_string())
        .collect()
}

fn populated_function_spec() -> FunctionSpec {
    FunctionSpec {
        fn_name: Some("f".into()),
        fn_crate: Some("c".into()),
        fn_binary: Some("b".into()),
        fn_arch: Some("x86_64".into()),
        fn_memory_mb: Some(128),
        fn_timeout_s: Some(5),
        fn_identity: Some("id".into()),
        fn_log_sink: Some("ls".into()),
        fn_tracing: Some(true),
        fn_collector: Some("sidecar".into()),
        fn_release_channel: Some("live".into()),
        fn_keep_revisions: Some(3),
        fn_max_concurrency: Some(10),
        fn_env: BTreeMap::from([("K".into(), "V".into())]),
        fn_endpoint: Some(FnEndpoint {
            public: Some(true),
            verify: Some("github_hmac_sha256".into()),
            verify_secret: Some("s".into()),
            max_body_kb: Some(64),
        }),
        fn_envelope: Some("trimmed".into()),
    }
}

fn populated_queue_spec() -> QueueSpec {
    QueueSpec {
        queue_name: Some("q".into()),
        queue_ordered: Some(true),
        queue_dedup: Some("message_id".into()),
        queue_ack_timeout_s: Some(30),
        queue_consumer_timeout_s: Some(10),
        queue_long_poll_s: Some(20),
        queue_retention_s: Some(3600),
        queue_encrypted: Some(true),
        queue_dead_letter: Some("dlq".into()),
        queue_max_deliveries: Some(5),
        queue_is_dead_letter: Some(false),
    }
}

fn populated_workflow_spec() -> WorkflowSpec {
    WorkflowSpec {
        wf_name: Some("w".into()),
        wf_class: Some("durable".into()),
        wf_identity: Some("id".into()),
        wf_log_sink: Some("ls".into()),
        wf_tracing: Some(true),
        wf_release_channel: Some("live".into()),
        wf_routes: vec![WfRoute {
            consumer: "c".into(),
            queue: "q".into(),
            dead_letter: "d".into(),
            order_by: Some("k".into()),
            order_by_fallback: Some("f".into()),
            events: vec!["e".into()],
        }],
        wf_start_at: Some("s".into()),
        wf_steps: BTreeMap::from([("s".into(), serde_yaml_ng::Value::Bool(true))]),
    }
}

fn populated_neutral_spec_keys() -> BTreeSet<String> {
    let identity = ServiceIdentitySpec {
        identity_name: Some("id".into()),
        identity_for: Some("function".into()),
        identity_grants: vec![IdentityGrant {
            to: "t".into(),
            verbs: vec!["read".into()],
        }],
    };
    let log_sink = LogSinkSpec {
        log_name: Some("l".into()),
        log_retention_days: Some(30),
    };
    let mut keys = mapping_keys(&populated_function_spec());
    keys.extend(mapping_keys(&populated_queue_spec()));
    keys.extend(mapping_keys(&populated_workflow_spec()));
    keys.extend(mapping_keys(&identity));
    keys.extend(mapping_keys(&log_sink));
    keys
}

#[test]
fn bare_neutral_declarations_validate_via_serde_and_refuse_codegen() {
    let cases = [
        ("function", "W08"),
        ("queue", "W04"),
        ("workflow", "W14"),
        ("service_identity", "W05"),
        ("log_sink", "W04"),
    ];
    for (rt, expected_row) in cases {
        let mut bare_map = serde_yaml_ng::Mapping::new();
        bare_map.insert(
            serde_yaml_ng::Value::String("type".into()),
            serde_yaml_ng::Value::String(rt.into()),
        );
        assert!(
            validate_neutral_resource("r", &bare_map).is_none(),
            "bare neutral '{rt}' should pass serde validation"
        );
        let yaml = with_resource(&format!("    type: {rt}\n"));
        assert!(check_unknown_fields(&yaml).is_empty());
        let config = parse_config(&yaml).expect("bare neutral parses");
        assert!(validate_config(&config).is_empty());
        let res = &config.resources["r"];
        for err in [
            check_script(res).expect_err("check refused"),
            apply_script(res).expect_err("apply refused"),
            state_query_script(res).expect_err("state_query refused"),
        ] {
            assert!(
                err.contains(expected_row) && err.contains(rt),
                "bare {rt} codegen error missing {expected_row}: {err}"
            );
        }
    }
}

#[test]
fn no_non_neutral_resource_field_collides_with_neutral_prefixes() {
    let neutral_keys = populated_neutral_spec_keys();
    let collisions: Vec<&str> = RESOURCE_FIELDS
        .iter()
        .copied()
        .filter(|field| !neutral_keys.contains(*field))
        .filter(|field| NEUTRAL_KEY_PREFIXES.iter().any(|p| field.starts_with(p)))
        .collect();
    assert!(
        collisions.is_empty(),
        "non-neutral RESOURCE_FIELDS entries collide with NEUTRAL_KEY_PREFIXES: {collisions:?}"
    );

    let resource_keys = mapping_keys(&Resource::default());
    let struct_collisions: Vec<&String> = resource_keys
        .iter()
        .filter(|field| NEUTRAL_KEY_PREFIXES.iter().any(|p| field.starts_with(p)))
        .collect();
    assert!(
        struct_collisions.is_empty(),
        "Resource struct fields collide with NEUTRAL_KEY_PREFIXES: {struct_collisions:?}"
    );
}

#[test]
fn neutral_spec_structs_match_resource_fields_bidirectionally() {
    let struct_keys = populated_neutral_spec_keys();
    let missing_from_known: Vec<&String> = struct_keys
        .iter()
        .filter(|k| !RESOURCE_FIELDS.contains(&k.as_str()))
        .collect();
    assert!(
        missing_from_known.is_empty(),
        "neutral spec struct fields missing from RESOURCE_FIELDS: {missing_from_known:?}"
    );

    let known_neutral: BTreeSet<String> = RESOURCE_FIELDS
        .iter()
        .copied()
        .filter(|k| is_neutral_key(k))
        .map(str::to_string)
        .collect();
    let extra_in_known: Vec<&String> = known_neutral
        .iter()
        .filter(|k| !struct_keys.contains(*k))
        .collect();
    assert!(
        extra_in_known.is_empty(),
        "neutral-prefixed keys in RESOURCE_FIELDS not covered by the 5 spec structs: {extra_in_known:?}"
    );
    assert_eq!(struct_keys, known_neutral);
}
