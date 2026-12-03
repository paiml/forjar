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
