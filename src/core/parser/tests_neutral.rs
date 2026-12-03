//! FJ-SERVERLESS-001 W01: a config using all five neutral types parses, and
//! misspelt or misplaced neutral keys are refused by name.

use super::{check_unknown_fields, parse_config};

const SAMPLE: &str = r#"
version: "1.0"
name: webhook-pipeline
resources:
  receiver:
    type: function
    provider: aws
    machine: localhost
    fn_name: gh-webhook-receiver
    fn_memory_mb: 256
    fn_identity: receiver-id
    fn_log_sink: receiver-logs
    fn_endpoint:
      public: true
      verify: github_hmac_sha256
  agents:
    type: queue
    provider: aws
    machine: localhost
    queue_name: gh-agents
    queue_ordered: true
    queue_dead_letter: agents-dlq
  router:
    type: workflow
    provider: aws
    machine: localhost
    wf_name: gh-webhook-router
    wf_class: durable
    wf_routes:
      - {consumer: agents, queue: agents, dead_letter: agents-dlq, events: [pull_request]}
    wf_start_at: route
  receiver-id:
    type: service_identity
    provider: aws
    machine: localhost
    identity_name: gh-webhook-receiver
    identity_for: function
    identity_grants:
      - {to: router, verbs: [start]}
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
fn sample_with_all_five_neutral_types_parses_and_passes_checks() {
    let config = parse_config(SAMPLE).expect("sample parses");
    assert_eq!(config.resources.len(), 5);
    let errors = check_unknown_fields(SAMPLE);
    assert!(
        errors.is_empty(),
        "unexpected errors: {:?}",
        errors.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
}

#[test]
fn misspelt_neutral_key_is_refused() {
    let yaml = with_resource("    type: function\n    fn_memroy_mb: 256\n");
    let errors = check_unknown_fields(&yaml);
    assert!(
        errors.iter().any(|e| e.message.contains("fn_memroy_mb")),
        "{:?}",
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
