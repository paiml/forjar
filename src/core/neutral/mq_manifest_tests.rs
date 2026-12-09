use super::*;
use crate::core::neutral::mq_spec::MqShapeId;

const VALID_MANIFEST: &str = r#"
version: "1.0"
name: fleet-merge-queue
resources:
  mq-logs:
    type: log_sink
    provider: aws
    machine: localhost
    log_name: gh-mq-logs
    log_retention_days: 30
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
    depends_on: [mq-logs, mq-events]
    wf_name: gh-mq-train
    wf_class: durable
    wf_identity: merge-id
  mq-hook:
    type: function
    provider: aws
    machine: localhost
    fn_name: gh-mq-hook
    fn_arch: arm64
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
    assert_eq!(m.functions.len(), 1);
    assert_eq!(m.log_sinks.len(), 1);
    assert_eq!(
        m.merge_queues["merges"].mq_name.as_deref(),
        Some("fleet-merge")
    );

    // Whitespace-padded cross-resource references and wf_class resolve cleanly via .trim()
    let padded = VALID_MANIFEST
        .replace("mq_events: mq-events", "mq_events: \" mq-events \"")
        .replace("mq_workflow: mq-train", "mq_workflow: \" mq-train \"")
        .replace("mq_identity: merge-id", "mq_identity: \" merge-id \"")
        .replace("wf_class: durable", "wf_class: \" durable \"");
    let mp = parse_and_validate_default_mq_manifest(&padded).expect("padded refs valid");
    assert_eq!(mp.merge_queues.len(), 1);

    // Narrower allowed_hotfix_actors passed to parse_and_validate_mq_manifest rejects with N22
    let err = parse_and_validate_mq_manifest(VALID_MANIFEST, &["arbiter-cop"]).unwrap_err();
    assert!(matches!(
        &err,
        MqManifestError::ShapeViolations { violations, .. }
            if violations.iter().any(|v| v.shape == MqShapeId::N22 && v.field == "mq_hotfix_actors")
    ));
}

#[test]
fn cross_resource_wiring_and_shape_defects_fail_closed() {
    // Absent, dangling, and mismatched mq_identity -> N20
    for yaml in [
        VALID_MANIFEST.replace("    mq_identity: merge-id\n", ""),
        VALID_MANIFEST.replace("identity_for: merge", "identity_for: function"),
        VALID_MANIFEST.replace("mq_identity: merge-id", "mq_identity: ghost-id"),
    ] {
        let err = parse_and_validate_default_mq_manifest(&yaml).unwrap_err();
        assert!(matches!(
            &err,
            MqManifestError::ShapeViolations { merge_queue, violations }
                if merge_queue == "merges"
                    && violations.iter().any(|v| v.shape == MqShapeId::N20 && v.field == "mq_identity")
        ));
        assert!(err.to_string().contains("N20_MqMergeIdentityNotAuthor"));
    }

    // Absent, dangling, and unordered mq_events -> N21
    for yaml in [
        VALID_MANIFEST.replace("    mq_events: mq-events\n", ""),
        VALID_MANIFEST.replace("queue_ordered: true", "queue_ordered: false"),
        VALID_MANIFEST.replace("mq_events: mq-events", "mq_events: ghost-queue"),
    ] {
        let err = parse_and_validate_default_mq_manifest(&yaml).unwrap_err();
        assert!(matches!(
            &err,
            MqManifestError::ShapeViolations { violations, .. }
                if violations.iter().any(|v| v.shape == MqShapeId::N21 && v.field == "mq_events")
        ));
    }

    // Shape violations N18, N19, N23 propagate through the manifest loader
    let bad_n18 = VALID_MANIFEST.replace("[ci/test, ci/lint, ci/comply]", "[]");
    assert!(matches!(
        parse_and_validate_default_mq_manifest(&bad_n18).unwrap_err(),
        MqManifestError::ShapeViolations { violations, .. }
            if violations.iter().any(|v| v.shape == MqShapeId::N18)
    ));
    let bad_n19 = VALID_MANIFEST.replace("mq_batch_max: 8", "mq_batch_max: 99");
    assert!(matches!(
        parse_and_validate_default_mq_manifest(&bad_n19).unwrap_err(),
        MqManifestError::ShapeViolations { violations, .. }
            if violations.iter().any(|v| v.shape == MqShapeId::N19)
    ));
    let bad_n23 = VALID_MANIFEST.replace("trailer: Pmat-Ticket", "trailer: Wrong");
    assert!(matches!(
        parse_and_validate_default_mq_manifest(&bad_n23).unwrap_err(),
        MqManifestError::ShapeViolations { violations, .. }
            if violations.iter().any(|v| v.shape == MqShapeId::N23)
    ));

    // Missing, dangling, and non-durable mq_workflow fail closed with distinct typed errors
    let no_wf = VALID_MANIFEST.replace("    mq_workflow: mq-train\n", "");
    let e_miss = parse_and_validate_default_mq_manifest(&no_wf).unwrap_err();
    assert_eq!(
        e_miss,
        MqManifestError::MissingWorkflowRef {
            merge_queue: "merges".into()
        }
    );
    assert!(e_miss
        .to_string()
        .contains("missing required `mq_workflow`"));

    let bad_wf_ref = VALID_MANIFEST.replace("mq_workflow: mq-train", "mq_workflow: ghost-wf");
    let e_dang = parse_and_validate_default_mq_manifest(&bad_wf_ref).unwrap_err();
    assert_eq!(
        e_dang,
        MqManifestError::DanglingWorkflowRef {
            merge_queue: "merges".into(),
            workflow: "ghost-wf".into(),
        }
    );
    assert!(e_dang.to_string().contains("missing workflow 'ghost-wf'"));

    let short_wf = VALID_MANIFEST.replace("wf_class: durable", "wf_class: short");
    let e_short = parse_and_validate_default_mq_manifest(&short_wf).unwrap_err();
    assert_eq!(
        e_short,
        MqManifestError::NonDurableWorkflow {
            merge_queue: "merges".into(),
            workflow: "mq-train".into(),
            actual_class: Some("short".into()),
        }
    );
    assert!(e_short.to_string().contains("must have wf_class 'durable'"));

    // Dangling and malformed depends_on fail closed
    let bad_dep = VALID_MANIFEST.replace("depends_on: [mq-logs, mq-events]", "depends_on: [ghost]");
    let e_dep = parse_and_validate_default_mq_manifest(&bad_dep).unwrap_err();
    assert_eq!(
        e_dep,
        MqManifestError::DanglingDependsOn {
            resource: "mq-train".into(),
            target: "ghost".into(),
        }
    );
    assert!(e_dep
        .to_string()
        .contains("depends_on missing resource 'ghost'"));

    for bad_dep_shape in ["depends_on: mq-logs", "depends_on: [\"\"]"] {
        let bad = VALID_MANIFEST.replace("depends_on: [mq-logs, mq-events]", bad_dep_shape);
        assert!(matches!(
            parse_and_validate_default_mq_manifest(&bad).unwrap_err(),
            MqManifestError::InvalidResourceEntry { .. }
        ));
    }
}

#[test]
fn malformed_entries_unknown_types_and_unprefixed_unknown_keys_fail_closed() {
    let e_yaml = parse_and_validate_default_mq_manifest("resources: [unclosed").unwrap_err();
    assert!(matches!(e_yaml, MqManifestError::YamlParse(_)));
    assert!(e_yaml.to_string().contains("YAML parse error"));

    let e_res = parse_and_validate_default_mq_manifest("version: \"1.0\"\n").unwrap_err();
    assert_eq!(e_res, MqManifestError::MissingResources);
    assert!(e_res.to_string().contains("missing top-level `resources`"));

    let e_none = parse_and_validate_default_mq_manifest(
        "resources:\n  logs:\n    type: log_sink\n    log_name: x\n",
    )
    .unwrap_err();
    assert_eq!(e_none, MqManifestError::NoMergeQueueDeclared);
    assert!(e_none.to_string().contains("no `type: merge_queue`"));

    // Non-string resource id, non-mapping body, missing `type`, and misspelled `type` fail closed
    let num_id = format!("{VALID_MANIFEST}  123:\n    type: merge_queue\n");
    assert!(matches!(
        parse_and_validate_default_mq_manifest(&num_id).unwrap_err(),
        MqManifestError::InvalidResourceEntry { .. }
    ));
    let list_body = format!("{VALID_MANIFEST}  bad:\n    - scalar\n");
    assert!(matches!(
        parse_and_validate_default_mq_manifest(&list_body).unwrap_err(),
        MqManifestError::InvalidResourceEntry { .. }
    ));
    let no_type = format!("{VALID_MANIFEST}  untyped:\n    mq_name: x\n");
    let e_untyped = parse_and_validate_default_mq_manifest(&no_type).unwrap_err();
    assert!(matches!(
        e_untyped,
        MqManifestError::InvalidResourceEntry { .. }
    ));
    assert!(e_untyped.to_string().contains("invalid resource entry"));

    let bad_type = format!("{VALID_MANIFEST}  typo:\n    type: merge-queue\n");
    let e_type = parse_and_validate_default_mq_manifest(&bad_type).unwrap_err();
    assert_eq!(
        e_type,
        MqManifestError::UnknownResourceType {
            resource: "typo".into(),
            kind: "merge-queue".into(),
        }
    );
    assert!(e_type
        .to_string()
        .contains("unknown resource type 'merge-queue'"));

    // Unknown keys fail closed via deny_unknown_fields across ALL six neutral resource types
    for (needle, bad_line, expected_res, expected_kind) in [
        (
            "mq_flake_retries: 1",
            "mq_bogus_key: 1",
            "merges",
            "merge_queue",
        ),
        (
            "mq_flake_retries: 1",
            "mqflake_retries: 1",
            "merges",
            "merge_queue",
        ),
        (
            "mq_flake_retries: 1",
            "batch_max: 8",
            "merges",
            "merge_queue",
        ),
        (
            "mq_flake_retries: 1",
            "queue_name: cross-type",
            "merges",
            "merge_queue",
        ),
        (
            "queue_encrypted: true",
            "queue_bogus: true",
            "mq-events",
            "queue",
        ),
        (
            "identity_name: gh-merge",
            "identity_bogus: x",
            "merge-id",
            "service_identity",
        ),
        (
            "wf_name: gh-mq-train",
            "wf_bogus: x",
            "mq-train",
            "workflow",
        ),
        ("fn_arch: arm64", "fn_bogus: x", "mq-hook", "function"),
        (
            "log_retention_days: 30",
            "queue_name: cross",
            "mq-logs",
            "log_sink",
        ),
    ] {
        let bad = VALID_MANIFEST.replace(needle, bad_line);
        let e_key = parse_and_validate_default_mq_manifest(&bad).unwrap_err();
        assert!(
            matches!(
                &e_key,
                MqManifestError::InvalidResourceSpec { resource, kind, .. }
                    if resource == expected_res && kind == expected_kind
            ),
            "expected InvalidResourceSpec({expected_res}, {expected_kind}) for '{bad_line}', got {e_key:?}"
        );
    }
}

#[test]
fn rejects_blank_padded_resource_ids_self_and_duplicate_depends_on() {
    for bad_id in ["\"\"", "\"   \"", "\" extra\"", "\"extra \""] {
        let yaml = format!("{VALID_MANIFEST}  {bad_id}:\n    type: log_sink\n    log_name: x\n");
        let err = parse_and_validate_default_mq_manifest(&yaml).unwrap_err();
        let raw = bad_id.trim_matches('"');
        assert_eq!(
            err,
            MqManifestError::InvalidResourceEntry {
                detail: format!(
                    "resource key '{raw}' must be non-empty without leading or trailing whitespace"
                ),
            }
        );
    }

    for self_dep in ["depends_on: [mq-train]", "depends_on: [\" mq-train \"]"] {
        let yaml = VALID_MANIFEST.replace("depends_on: [mq-logs, mq-events]", self_dep);
        let err = parse_and_validate_default_mq_manifest(&yaml).unwrap_err();
        assert_eq!(
            err,
            MqManifestError::InvalidResourceEntry {
                detail: "resource 'mq-train' `depends_on` cannot reference itself".into(),
            }
        );
    }

    for dup_dep in [
        "depends_on: [mq-logs, mq-logs]",
        "depends_on: [mq-logs, \" mq-logs \"]",
    ] {
        let yaml = VALID_MANIFEST.replace("depends_on: [mq-logs, mq-events]", dup_dep);
        let err = parse_and_validate_default_mq_manifest(&yaml).unwrap_err();
        assert_eq!(
            err,
            MqManifestError::InvalidResourceEntry {
                detail: "resource 'mq-train' `depends_on` contains duplicate target 'mq-logs'"
                    .into(),
            }
        );
    }
}
