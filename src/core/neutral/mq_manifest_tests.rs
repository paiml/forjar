use super::*;
use crate::core::neutral::mq_spec::MqShapeId;

const VALID_MANIFEST: &str = r#"
version: "1.0"
name: fleet-merge-queue
resources:
  mq-events:
    type: queue
    provider: aws
    machine: localhost
    queue_name: gh-mq-events
    queue_ordered: true
    queue_dedup: message_id
    queue_encrypted: true
  merge-id:
    type: service_identity
    provider: aws
    machine: localhost
    identity_name: gh-merge
    identity_for: merge
    identity_grants:
      - {to: mq-train, verbs: [start]}
  mq-train:
    type: workflow
    provider: aws
    machine: localhost
    wf_name: gh-mq-train
    wf_class: durable
    wf_identity: merge-id
  merges:
    type: merge_queue
    provider: aws
    machine: localhost
    mq_name: fleet-merge
    mq_repos: [paiml/aprender, paiml/forjar]
    mq_events: mq-events
    mq_workflow: mq-train
    mq_identity: merge-id
    mq_merge_as: app
    mq_required_checks: [ci/test, ci/lint, ci/comply]
    mq_entry: {label: merge-queue, min_approvals: 1, receipt: prah-quorum, receipt_bound_to: head_sha, trailer: Pmat-Ticket}
    mq_priorities: [hotfix, normal]
    mq_hotfix_actors: [arbiter-cop, noahgift]
    mq_batch_max: 8
    mq_speculation_depth: 2
    mq_bisect: parallel_prefix
    mq_check_timeout_s: 1800
    mq_flake_retries: 1
    mq_method: fast_forward_tested_commit
"#;

#[test]
fn valid_multi_resource_manifest_resolves_and_validates_all_wiring() {
    let m = parse_and_validate_default_mq_manifest(VALID_MANIFEST).expect("valid manifest");
    assert_eq!(m.merge_queues.len(), 1);
    assert_eq!(m.queues.len(), 1);
    assert_eq!(m.identities.len(), 1);
    assert_eq!(m.workflows.len(), 1);
    assert_eq!(
        m.merge_queues["merges"].mq_name.as_deref(),
        Some("fleet-merge")
    );
}

#[test]
fn cross_resource_wiring_defects_fail_closed_with_typed_errors() {
    // 1. Wrong identity_for ("function" instead of "merge") trips N20 across resources
    let bad_id = VALID_MANIFEST.replace("identity_for: merge", "identity_for: function");
    let err = parse_and_validate_default_mq_manifest(&bad_id).unwrap_err();
    assert!(matches!(
        &err,
        MqManifestError::ShapeViolations { merge_queue, violations }
            if merge_queue == "merges"
                && violations.iter().any(|v| v.shape == MqShapeId::N20 && v.field == "mq_identity")
    ));
    assert!(err.to_string().contains("N20_MqMergeIdentityNotAuthor"));

    // 2. Unordered events queue trips N21 across resources
    let bad_q = VALID_MANIFEST.replace("queue_ordered: true", "queue_ordered: false");
    let err = parse_and_validate_default_mq_manifest(&bad_q).unwrap_err();
    assert!(matches!(
        &err,
        MqManifestError::ShapeViolations { violations, .. }
            if violations.iter().any(|v| v.shape == MqShapeId::N21 && v.field == "mq_events")
    ));

    // 3. Dangling mq_workflow ref fails closed
    let bad_wf_ref = VALID_MANIFEST.replace("mq_workflow: mq-train", "mq_workflow: ghost-wf");
    let err = parse_and_validate_default_mq_manifest(&bad_wf_ref).unwrap_err();
    assert_eq!(
        err,
        MqManifestError::DanglingWorkflowRef {
            merge_queue: "merges".into(),
            workflow: "ghost-wf".into(),
        }
    );
    assert!(err.to_string().contains("missing workflow 'ghost-wf'"));

    // 4. Short (non-durable) workflow fails closed
    let short_wf = VALID_MANIFEST.replace("wf_class: durable", "wf_class: short");
    let err = parse_and_validate_default_mq_manifest(&short_wf).unwrap_err();
    assert_eq!(
        err,
        MqManifestError::NonDurableWorkflow {
            merge_queue: "merges".into(),
            workflow: "mq-train".into(),
            actual_class: Some("short".into()),
        }
    );
    assert!(err.to_string().contains("must have wf_class 'durable'"));
}

#[test]
fn malformed_yaml_missing_resources_no_mq_and_unknown_key_fail_closed() {
    let e_yaml = parse_and_validate_default_mq_manifest("resources: [unclosed").unwrap_err();
    assert!(matches!(e_yaml, MqManifestError::YamlParse(_)));
    assert!(e_yaml.to_string().contains("YAML parse error"));

    let e_res = parse_and_validate_default_mq_manifest("version: \"1.0\"\n").unwrap_err();
    assert_eq!(e_res, MqManifestError::MissingResources);
    assert!(e_res.to_string().contains("missing top-level `resources`"));

    let e_none = parse_and_validate_default_mq_manifest(
        "resources:\n  f:\n    type: file\n    path: /tmp/x\n",
    )
    .unwrap_err();
    assert_eq!(e_none, MqManifestError::NoMergeQueueDeclared);
    assert!(e_none.to_string().contains("no `type: merge_queue`"));

    let bad_key = VALID_MANIFEST.replace("mq_flake_retries: 1", "mq_bogus_key: 1");
    let e_key = parse_and_validate_default_mq_manifest(&bad_key).unwrap_err();
    assert!(matches!(
        &e_key,
        MqManifestError::InvalidResourceSpec { resource, kind, detail }
            if resource == "merges" && kind == "merge_queue" && detail.contains("mq_bogus_key")
    ));
    assert!(e_key
        .to_string()
        .contains("resource 'merges' (merge_queue)"));
}
