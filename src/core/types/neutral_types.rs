//! FJ-SERVERLESS-001 W01: neutral intent declarations.
//!
//! The YAML names intent; a provider renders it later (W02 onward). These
//! structs are the declared shape of five neutral resource types, with field
//! names equal to the YAML keys in spec 2.1. Each struct is
//! `deny_unknown_fields`, so a misspelt or misplaced key is refused by name.
//!
//! The keys are not flattened into `Resource` (serde cannot combine `flatten`
//! with `deny_unknown_fields`). The parser checks each neutral resource's keys
//! against its struct (`parser::neutral_validate`). No apply or script
//! behaviour lives here: see [`not_implemented_until`].

use super::resource_enums::ResourceType;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// `type: function` (spec 2.1 `fn_*` keys).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionSpec {
    /// Deployed function name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_name: Option<String>,
    /// Crate the function is built from; used for the Cargo metadata agreement check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_crate: Option<String>,
    /// Built artifact (the output of a `build` resource).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_binary: Option<String>,
    /// `x86_64` or `arm64`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_arch: Option<String>,
    /// Memory limit in megabytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_memory_mb: Option<u32>,
    /// Timeout in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_timeout_s: Option<u32>,
    /// Identity resource the function runs as (a `service_identity`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_identity: Option<String>,
    /// Log sink resource the function writes to (a `log_sink`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_log_sink: Option<String>,
    /// Emit trace spans.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_tracing: Option<bool>,
    /// Collector wiring, e.g. `sidecar`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_collector: Option<String>,
    /// Release channel the live alias points at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_release_channel: Option<String>,
    /// Number of published revisions kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_keep_revisions: Option<u32>,
    /// Maximum concurrent invocations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_max_concurrency: Option<u32>,
    /// Environment variables passed to the function.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fn_env: BTreeMap<String, String>,
    /// Public HTTP endpoint, when the function is reachable from outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_endpoint: Option<FnEndpoint>,
    /// Event envelope shape, e.g. `trimmed` (decision 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fn_envelope: Option<String>,
}

/// Nested `fn_endpoint:` mapping of a function.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FnEndpoint {
    /// Reachable without a network boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<bool>,
    /// Request verification scheme, e.g. `github_hmac_sha256`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify: Option<String>,
    /// Secret reference used by `verify`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_secret: Option<String>,
    /// Largest accepted request body, in kilobytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_body_kb: Option<u32>,
}

/// `type: queue` (spec 2.1 `queue_*` keys).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueSpec {
    /// Queue name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_name: Option<String>,
    /// First-in, first-out delivery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_ordered: Option<bool>,
    /// Deduplication key, e.g. `message_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_dedup: Option<String>,
    /// Visibility timeout in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_ack_timeout_s: Option<u32>,
    /// Consumer processing timeout in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_consumer_timeout_s: Option<u32>,
    /// Long-poll wait in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_long_poll_s: Option<u32>,
    /// Message retention in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_retention_s: Option<u32>,
    /// Server-side encryption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_encrypted: Option<bool>,
    /// Name of the dead-letter queue resource.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_dead_letter: Option<String>,
    /// Deliveries before a message moves to the dead-letter queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_max_deliveries: Option<u32>,
    /// This queue is itself a dead-letter queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_is_dead_letter: Option<bool>,
}

/// `type: workflow` (spec 2.1 `wf_*` keys).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowSpec {
    /// Workflow name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wf_name: Option<String>,
    /// `short` or `durable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wf_class: Option<String>,
    /// Identity resource the workflow runs as (a `service_identity`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wf_identity: Option<String>,
    /// Log sink resource the workflow writes to (a `log_sink`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wf_log_sink: Option<String>,
    /// Emit trace spans.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wf_tracing: Option<bool>,
    /// Release channel the live alias points at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wf_release_channel: Option<String>,
    /// Routing table: one row per consumer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wf_routes: Vec<WfRoute>,
    /// Name of the first step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wf_start_at: Option<String>,
    /// Step table, keyed by step name. Typed in W18 (workflow model).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wf_steps: BTreeMap<String, serde_yaml_ng::Value>,
}

/// One `wf_routes` row (spec 2.1).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WfRoute {
    /// Consumer name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consumer: Option<String>,
    /// Queue resource the consumer reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<String>,
    /// Dead-letter queue resource for the consumer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dead_letter: Option<String>,
    /// Ordering key template, e.g. `repository#pr_number`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_by: Option<String>,
    /// Ordering key used when the event carries no PR number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_by_fallback: Option<String>,
    /// Event types routed to this consumer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
}

/// `type: service_identity` (spec 2.1 `identity_*` keys).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceIdentitySpec {
    /// Identity name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_name: Option<String>,
    /// What the identity runs: `function`, `workflow`, `compute`, `consumer` or `merge`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_for: Option<String>,
    /// Grants, one per target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub identity_grants: Vec<IdentityGrant>,
}

/// One `identity_grants` row: a target and the verbs allowed on it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdentityGrant {
    /// Declared resource name, `secret:<name>`, or `tracing`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Verbs granted on the target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verbs: Vec<String>,
}

/// `type: log_sink` (spec 2.1 `log_*` keys).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogSinkSpec {
    /// Log group name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_name: Option<String>,
    /// Retention in days.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_retention_days: Option<u32>,
}

/// The YAML key prefixes owned by the five neutral types.
pub const NEUTRAL_KEY_PREFIXES: &[&str] = &["fn_", "queue_", "wf_", "identity_", "log_"];

/// Whether a key belongs to one of the neutral spec structs.
pub fn is_neutral_key(key: &str) -> bool {
    NEUTRAL_KEY_PREFIXES.iter().any(|p| key.starts_with(p))
}

/// Refusal for a neutral type that has no executor yet, naming the row that
/// adds it. `None` for every other type.
pub fn not_implemented_until(rt: &ResourceType) -> Option<String> {
    let row = match rt {
        ResourceType::Function => "W08",
        ResourceType::Queue | ResourceType::LogSink => "W04",
        ResourceType::Workflow => "W14",
        ResourceType::ServiceIdentity => "W05",
        _ => return None,
    };
    Some(format!(
        "resource type '{rt}' is neutral: its apply is not implemented until {row} \
         (FJ-SERVERLESS-001); the declaration parses and validates"
    ))
}
