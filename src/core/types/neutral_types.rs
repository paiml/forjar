//! FJ-SERVERLESS-001 W01: neutral intent declarations.
//!
//! The YAML names intent; a provider renders it later (W02 onward). These
//! structs are the declared shape of five neutral resource types, with field
//! names equal to the YAML keys in spec 2.1. Each struct is
//! `deny_unknown_fields`, so a misspelt or misplaced key is refused by name.
//!
//! The keys are not flattened into `Resource` (serde cannot combine `flatten`
//! with `deny_unknown_fields`). Parser wiring for these structs lands in a later
//! row (W01b). No apply or script behaviour lives here.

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
