//! FJ-SERVERLESS-001 W01: serde roundtrip and unknown-key refusal per spec struct.

use super::neutral_types::*;

fn roundtrip<T>(yaml: &str) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let first: T = serde_yaml_ng::from_str(yaml).expect("first parse");
    let emitted = serde_yaml_ng::to_string(&first).expect("serialise");
    let second: T = serde_yaml_ng::from_str(&emitted).expect("re-parse");
    assert_eq!(first, second, "roundtrip changed the value:\n{emitted}");
    second
}

#[test]
fn function_roundtrip_keeps_every_key() {
    let f: FunctionSpec = roundtrip(
        r#"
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
"#,
    );
    assert_eq!(f.fn_memory_mb, Some(256));
    assert_eq!(
        f.fn_endpoint.as_ref().and_then(|e| e.max_body_kb),
        Some(512)
    );
    assert_eq!(f.fn_env.len(), 1);
}

#[test]
fn function_unknown_key_rejected() {
    let err = serde_yaml_ng::from_str::<FunctionSpec>("fn_name: x\nfn_memroy_mb: 256\n")
        .expect_err("misspelt key must be refused");
    assert!(err.to_string().contains("fn_memroy_mb"), "{err}");
}

#[test]
fn function_nested_endpoint_unknown_key_rejected() {
    let err = serde_yaml_ng::from_str::<FunctionSpec>("fn_endpoint:\n  public: true\n  bogus: 1\n")
        .expect_err("nested unknown key must be refused");
    assert!(err.to_string().contains("bogus"), "{err}");
}

#[test]
fn queue_roundtrip_keeps_every_key() {
    let q: QueueSpec = roundtrip(
        r#"
queue_name: gh-mq-events
queue_ordered: true
queue_dedup: message_id
queue_ack_timeout_s: 180
queue_consumer_timeout_s: 30
queue_long_poll_s: 20
queue_retention_s: 345600
queue_encrypted: true
queue_dead_letter: mq-events-dlq
queue_max_deliveries: 5
"#,
    );
    assert_eq!(q.queue_max_deliveries, Some(5));
}

#[test]
fn queue_unknown_key_rejected() {
    let err = serde_yaml_ng::from_str::<QueueSpec>("queue_name: q\nqueue_ordred: true\n")
        .expect_err("misspelt key must be refused");
    assert!(err.to_string().contains("queue_ordred"), "{err}");
}

#[test]
fn workflow_roundtrip_keeps_every_key() {
    let w: WorkflowSpec = roundtrip(
        r#"
wf_name: gh-webhook-router
wf_class: durable
wf_identity: router-id
wf_log_sink: router-logs
wf_tracing: true
wf_release_channel: live
wf_start_at: route
wf_routes:
  - {consumer: agents, queue: agents, dead_letter: agents-dlq, order_by: "repository#pr_number", order_by_fallback: repository, events: [pull_request, check_run]}
  - {consumer: mq-events, queue: mq-events, dead_letter: mq-events-dlq, order_by: repository, events: [push]}
wf_steps:
  route:
    choice:
      - when: {path: $.event, in: [pull_request, push]}
        next: select
    default: drop
  drop: {succeed: true}
"#,
    );
    assert_eq!(w.wf_routes.len(), 2);
    assert_eq!(w.wf_routes[0].dead_letter, "agents-dlq");
    assert_eq!(w.wf_steps.len(), 2);
}

#[test]
fn workflow_unknown_key_rejected() {
    let err = serde_yaml_ng::from_str::<WorkflowSpec>("wf_name: r\nwf_clas: durable\n")
        .expect_err("misspelt key must be refused");
    assert!(err.to_string().contains("wf_clas"), "{err}");
}

#[test]
fn workflow_route_unknown_key_rejected() {
    let err = serde_yaml_ng::from_str::<WorkflowSpec>(
        "wf_routes:\n  - {consumer: a, queue: a, dead_letter: d, order_by: r, events: [push], bogus: 1}\n",
    )
    .expect_err("unknown key inside a route must be refused");
    assert!(err.to_string().contains("bogus"), "{err}");
}

#[test]
fn service_identity_roundtrip_keeps_every_key() {
    let s: ServiceIdentitySpec = roundtrip(
        r#"
identity_name: gh-webhook-receiver
identity_for: function
identity_grants:
  - {to: router, verbs: [start]}
  - {to: receiver-logs, verbs: [write]}
  - {to: secret:fleet/gh-webhook-secret, verbs: [read]}
  - {to: tracing, verbs: [write]}
"#,
    );
    assert_eq!(s.identity_grants.len(), 4);
    assert_eq!(s.identity_grants[0].verbs, vec!["start".to_string()]);
}

#[test]
fn service_identity_unknown_key_rejected() {
    let err = serde_yaml_ng::from_str::<ServiceIdentitySpec>(
        "identity_name: x\nidentity_form: function\n",
    )
    .expect_err("misspelt key must be refused");
    assert!(err.to_string().contains("identity_form"), "{err}");
}

#[test]
fn service_identity_grant_unknown_key_rejected() {
    let err = serde_yaml_ng::from_str::<ServiceIdentitySpec>(
        "identity_grants:\n  - {to: router, verb: [start]}\n",
    )
    .expect_err("misspelt grant key must be refused");
    assert!(err.to_string().contains("verb"), "{err}");
}

#[test]
fn log_sink_roundtrip_keeps_every_key() {
    let l: LogSinkSpec = roundtrip("log_name: gh-webhook-receiver\nlog_retention_days: 30\n");
    assert_eq!(l.log_retention_days, Some(30));
}

#[test]
fn log_sink_unknown_key_rejected() {
    let err = serde_yaml_ng::from_str::<LogSinkSpec>("log_name: x\nlog_retention: 30\n")
        .expect_err("misspelt key must be refused");
    assert!(err.to_string().contains("log_retention"), "{err}");
}

#[test]
fn neutral_type_names_parse_into_resource_type_variants() {
    use crate::core::types::ResourceType;
    let cases = [
        ("function", ResourceType::Function),
        ("queue", ResourceType::Queue),
        ("workflow", ResourceType::Workflow),
        ("service_identity", ResourceType::ServiceIdentity),
        ("log_sink", ResourceType::LogSink),
    ];
    for (name, expected) in cases {
        let parsed: ResourceType = serde_yaml_ng::from_str(name).expect(name);
        assert_eq!(parsed, expected, "{name}");
        assert_eq!(parsed.to_string(), name);
    }
}
