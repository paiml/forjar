//! FJ-SERVERLESS-001 W01: serde roundtrip and unknown-key refusal per spec struct.

use super::neutral_types::*;
use super::ResourceType;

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
fn workflow_roundtrip_keeps_routes_and_steps() {
    let w: WorkflowSpec = roundtrip(
        r#"
wf_name: gh-webhook-router
wf_class: durable
wf_identity: router-id
wf_log_sink: router-logs
wf_tracing: true
wf_release_channel: live
wf_routes:
  - {consumer: agents, queue: agents, dead_letter: agents-dlq, order_by: "repository#pr_number", order_by_fallback: repository, events: [pull_request, check_run]}
wf_start_at: route
wf_steps:
  route:
    choice:
      - when: {path: $.event, in: [pull_request]}
        next: select
    default: drop
  drop: {succeed: true}
"#,
    );
    assert_eq!(w.wf_routes.len(), 1);
    assert_eq!(w.wf_routes[0].events, ["pull_request", "check_run"]);
    assert_eq!(w.wf_steps.len(), 2);
}

#[test]
fn workflow_unknown_key_rejected_at_top_and_in_route() {
    let top = serde_yaml_ng::from_str::<WorkflowSpec>("wf_name: r\nwf_clas: durable\n")
        .expect_err("misspelt key must be refused");
    assert!(top.to_string().contains("wf_clas"), "{top}");
    let route = serde_yaml_ng::from_str::<WorkflowSpec>(
        "wf_routes:\n  - {consumer: a, queue: a, extra: 1}\n",
    )
    .expect_err("unknown route key must be refused");
    assert!(route.to_string().contains("extra"), "{route}");
}

#[test]
fn service_identity_roundtrip_keeps_grants() {
    let s: ServiceIdentitySpec = roundtrip(
        r#"
identity_name: gh-webhook-router
identity_for: workflow
identity_grants:
  - {to: agents, verbs: [send]}
  - {to: secret:fleet/gh-webhook-secret, verbs: [read]}
"#,
    );
    assert_eq!(s.identity_grants.len(), 2);
    assert_eq!(s.identity_grants[0].to.as_deref(), Some("agents"));
}

#[test]
fn service_identity_unknown_key_rejected_at_top_and_in_grant() {
    let top = serde_yaml_ng::from_str::<ServiceIdentitySpec>("identity_nam: x\n")
        .expect_err("misspelt key must be refused");
    assert!(top.to_string().contains("identity_nam"), "{top}");
    let grant = serde_yaml_ng::from_str::<ServiceIdentitySpec>(
        "identity_grants:\n  - {to: a, verb: [send]}\n",
    )
    .expect_err("unknown grant key must be refused");
    assert!(grant.to_string().contains("verb"), "{grant}");
}

#[test]
fn log_sink_roundtrip_keeps_retention() {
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
fn neutral_types_parse_from_their_yaml_names() {
    for (name, rt) in [
        ("function", ResourceType::Function),
        ("queue", ResourceType::Queue),
        ("workflow", ResourceType::Workflow),
        ("service_identity", ResourceType::ServiceIdentity),
        ("log_sink", ResourceType::LogSink),
    ] {
        let parsed: ResourceType = serde_yaml_ng::from_str(name).expect("type name parses");
        assert_eq!(parsed, rt);
        assert_eq!(rt.to_string(), name);
    }
}

#[test]
fn neutral_apply_is_refused_by_named_row_and_other_types_untouched() {
    let msg = not_implemented_until(&ResourceType::Function).expect("function refused");
    assert!(
        msg.contains("W08") && msg.contains("not implemented"),
        "{msg}"
    );
    assert!(not_implemented_until(&ResourceType::Queue)
        .unwrap()
        .contains("W04"));
    assert!(not_implemented_until(&ResourceType::Workflow)
        .unwrap()
        .contains("W14"));
    assert!(not_implemented_until(&ResourceType::ServiceIdentity)
        .unwrap()
        .contains("W05"));
    assert!(not_implemented_until(&ResourceType::LogSink)
        .unwrap()
        .contains("W04"));
    assert!(not_implemented_until(&ResourceType::File).is_none());
}
