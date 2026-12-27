//! FJ-036: every field on `Resource` must appear in `RESOURCE_FIELDS`.
//!
//! # The defect this pins
//!
//! `RESOURCE_FIELDS` is a hand-maintained list of valid YAML keys, consumed by
//! the unknown-field checker. A field added to `Resource` without a matching
//! entry here is accepted by serde and then **rejected by validation** with
//! `unknown field 'x'` — so the feature is undeclarable in YAML while its Rust
//! side is fully implemented and fully tested.
//!
//! That is not hypothetical: the five `budget_*` fields of the `disk_budget`
//! resource shipped with a green `cargo test` (12,831 passing, including 51
//! for the resource itself) and every machine declaration using them failed
//! with "unknown field" until this list was updated. The Rust tests could not
//! see it because none of them go through YAML validation.
//!
//! # Why this reflects instead of listing fields
//!
//! A hand-written list of fields to check has the same failure mode as the
//! hand-written list it is checking. This walks the SERIALISED form of
//! `Resource`, so a field added later is covered without anyone remembering to
//! come back here.

use super::known_fields::{POLICY_FIELDS, RESOURCE_FIELDS};
use super::unknown_fields::detect_unknown_fields;
use crate::core::types::{Policy, Resource};

#[test]
fn every_policy_field_is_declarable_in_yaml() {
    let base = serde_yaml_ng::to_value(Policy::default()).expect("Policy serialises");
    let serde_yaml_ng::Value::Mapping(map) = base else {
        panic!("Policy is a struct");
    };

    let missing: Vec<String> = map
        .iter()
        .filter_map(|(k, _)| k.as_str())
        .filter(|name| !POLICY_FIELDS.contains(name))
        .map(str::to_string)
        .collect();

    assert!(
        missing.is_empty(),
        "these fields exist on `Policy` but are not in `POLICY_FIELDS`, so any \
         forjar.yaml using them fails validation with `unknown field` ({} of {}):\n  {}\n\n\
         Add each to POLICY_FIELDS in src/core/parser/known_fields.rs.",
        missing.len(),
        map.len(),
        missing.join("\n  ")
    );
}

#[test]
fn policy_metric_keys_pass_unknown_field_check() {
    let yaml = r#"
version: "1.0"
name: test
policy:
  metrics_max_apply_duration_s: 30
  metrics_max_drift: 2
"#;
    let unknowns = detect_unknown_fields(yaml).unwrap();
    let keys: Vec<&str> = unknowns.iter().map(|u| u.key.as_str()).collect();
    assert!(
        keys.is_empty(),
        "policy metric keys must be accepted, got unknown fields: {keys:?}"
    );
}

#[test]
fn every_resource_field_is_declarable_in_yaml() {
    let base = serde_yaml_ng::to_value(Resource::default()).expect("Resource serialises");
    let serde_yaml_ng::Value::Mapping(map) = base else {
        panic!("Resource is a struct");
    };

    let missing: Vec<String> = map
        .iter()
        .filter_map(|(k, _)| k.as_str())
        .filter(|name| !RESOURCE_FIELDS.contains(name))
        .map(str::to_string)
        .collect();

    assert!(
        missing.is_empty(),
        "these fields exist on `Resource` but are not in `RESOURCE_FIELDS`, so any \
         forjar.yaml using them fails validation with `unknown field` ({} of {}):\n  {}\n\n\
         Add each to RESOURCE_FIELDS in src/core/parser/known_fields.rs.",
        missing.len(),
        map.len(),
        missing.join("\n  ")
    );
}

#[test]
fn resource_fields_has_no_stale_entries() {
    // The other direction: an entry for a field that no longer exists silently
    // accepts a typo'd key forever.
    let base = serde_yaml_ng::to_value(Resource::default()).expect("Resource serialises");
    let serde_yaml_ng::Value::Mapping(map) = base else {
        panic!("Resource is a struct");
    };
    let real: Vec<&str> = map.iter().filter_map(|(k, _)| k.as_str()).collect();

    // Aliases accepted in YAML that do not correspond 1:1 to a struct field.
    // `max_age` / `pattern` (forjar#847) are real fields but skip serialising
    // when unset, so a default `Resource` does not show them — and that skip is
    // what keeps every existing resource's desired-state hash unchanged.
    // The seven `cloud_*` keys (FJ-861) skip serialising when unset for the same reason.
    // `entrypoint` (PMAT-989) is the same: skipped when empty, so a default
    // `Resource` does not show it and existing desired-state hashes are unchanged.
    const ALIASES: &[&str] = &[
        "budget_inode_high_watermark_pct",
        "budget_inode_target_used_pct",
        "budget_remove_dirs",
        "type",
        "moved_from",
        "max_age",
        "pattern",
        "entrypoint",
        "cloud_region",
        "cloud_instance_type",
        "cloud_instance_types",
        "cloud_count",
        "cloud_max_price",
        "cloud_max_lifetime_min",
        "cloud_budget_cap_usd_day",
        "cloud_kill_switch",
        "cloud_parity_gate",
        "cloud_subnet_id",
        "cloud_security_group_ids",
        "cloud_availability_zone",
        "cloud_availability_zones",
        "cloud_instance_profile",
        "cloud_ami",
        "cloud_root_volume_gb",
        "cloud_root_volume_type",
        "cloud_data_volume_gb",
        "cloud_data_volume_type",
        "cloud_data_volume_iops",
        "cloud_data_volume_throughput",
        "cloud_volume_tags",
        "cloud_user_data_file",
        "iam_role",
        "iam_path",
        "iam_description",
        "iam_trust",
        "iam_inline_policies",
        "iam_managed_policy_arns",
        "iam_max_session_duration",
        "iam_tags",
        // FJ-CODEBUILD-001 row 1: skip when unset, so not on `Resource::default()`.
        "aws_account",
        "aws_region",
        // FJ-CODEBUILD-001 row 7: skip when unset.
        "cb_buildspec",
        "s3_bucket",
        "s3_region",
        "s3_private",
        "s3_sse",
        "s3_tls_only",
        "s3_versioning",
        "s3_noncurrent_expire_days",
        "lambda_function",
        "lambda_region",
        "lambda_arch",
        "lambda_crate",
        "lambda_bin",
        "lambda_role",
        "lambda_memory",
        "lambda_timeout",
        "lambda_alias",
        "lambda_env",
        "url_function",
        "url_region",
        "url_auth",
        "url_verify",
        "url_qualifier",
        "sqs_queue",
        "sqs_region",
        "sqs_fifo",
        "sqs_visibility_timeout_s",
        "sqs_retention_s",
        "sqs_receive_wait_s",
        "sqs_dlq",
        "sqs_max_receive",
        "sqs_sse",
        "sqs_tags",
        "ami_base",
        "ami_image_file",
        "ami_region",
        "ami_fleet_digest",
        "ami_keep_last",
        "spot_phase",
        "spot_pin_file",
        "spot_pin_id_key",
        "spot_pin_s3_key_key",
        "spot_pin_sha256_key",
        "spot_image_bucket",
        "spot_instance_types",
        "spot_region",
        "spot_az",
        "spot_subnet",
        "spot_ami",
        "spot_ttl_min",
        "spot_seats",
        "spot_owner",
        "spot_max_boxes",
        "spot_max_usd_per_hour",
        "spot_price_usd_per_hour",
        "spot_market",
        "spot_runner_org",
        "spot_runner_group",
        "spot_runner_labels",
        "spot_jit_source",
        "spot_evidence_dest",
        // FJ-SERVERLESS-001 W01 neutral keys: typed in types/neutral_types.rs
        // (deny_unknown_fields), not Resource fields. Listed here so the
        // unknown-field pass accepts them on the neutral resource types.
        "fn_name",
        "fn_crate",
        "fn_binary",
        "fn_arch",
        "fn_memory_mb",
        "fn_timeout_s",
        "fn_identity",
        "fn_log_sink",
        "fn_tracing",
        "fn_collector",
        "fn_release_channel",
        "fn_keep_revisions",
        "fn_max_concurrency",
        "fn_env",
        "fn_endpoint",
        "fn_envelope",
        "queue_name",
        "queue_ordered",
        "queue_dedup",
        "queue_ack_timeout_s",
        "queue_consumer_timeout_s",
        "queue_long_poll_s",
        "queue_retention_s",
        "queue_encrypted",
        "queue_dead_letter",
        "queue_max_deliveries",
        "queue_is_dead_letter",
        "wf_name",
        "wf_class",
        "wf_identity",
        "wf_log_sink",
        "wf_tracing",
        "wf_release_channel",
        "wf_routes",
        "wf_start_at",
        "wf_steps",
        "identity_name",
        "identity_for",
        "identity_grants",
        "log_name",
        "log_retention_days",
        // Real `Resource` field that skips serialising when unset, so `real` never sees it.
        "contract",
    ];

    let stale: Vec<&&str> = RESOURCE_FIELDS
        .iter()
        .filter(|f| !real.contains(f) && !ALIASES.contains(f))
        .collect();

    assert!(
        stale.is_empty(),
        "`RESOURCE_FIELDS` lists keys that are not fields on `Resource`; a typo matching \
         one of these would be silently accepted:\n  {stale:?}"
    );
}

// FJ-CODEBUILD-001 row 7: `cb_buildspec` is a real YAML resource key. It must be
// in RESOURCE_FIELDS itself; the stale-entries exemption list above only stops
// the stale check firing and does not make the key declarable.
#[test]
fn cb_buildspec_is_not_reported_as_an_unknown_field() {
    let yaml = r#"
version: "1.0"
name: test
resources:
  project:
    type: file
    machine: local
    path: /tmp/buildspec-check
    cb_buildspec: buildspec.yml
"#;
    let unknowns = detect_unknown_fields(yaml).unwrap();
    let keys: Vec<&str> = unknowns.iter().map(|u| u.key.as_str()).collect();
    assert!(
        keys.is_empty(),
        "cb_buildspec must be a known resource key, got unknown fields: {keys:?}"
    );
}

// A full YAML parse (not a hand-built struct) must set the flattened field.
#[test]
fn cb_buildspec_yaml_parses_into_the_codebuild_field() {
    let yaml = r#"
version: "1.0"
name: test
resources:
  project:
    type: file
    machine: local
    path: /tmp/buildspec-check
    cb_buildspec: buildspec.yml
"#;
    let cfg: crate::core::types::ForjarConfig = serde_yaml_ng::from_str(yaml).unwrap();
    let r = cfg.resources.get("project").expect("resource parsed");
    assert_eq!(
        r.cloud.codebuild.cb_buildspec.as_deref(),
        Some("buildspec.yml")
    );
}
