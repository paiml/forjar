//! W04: `sqs_queue` declaration fields. Flattened into `Resource`; every field skips
//! serialising when unset, so no existing desired-state hash moves.

use std::collections::BTreeMap;

/// Declaration fields for an `sqs_queue` resource.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SqsSpec {
    /// Queue name: 1-80 of `A-Za-z0-9_-`; a FIFO queue ends in `.fifo`.
    #[serde(rename = "sqs_queue", skip_serializing_if = "Option::is_none")]
    pub queue: Option<String>,
    /// AWS region, e.g. `us-east-1`.
    #[serde(rename = "sqs_region", skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// FIFO queue; must match the `.fifo` suffix. Defaults to false.
    #[serde(rename = "sqs_fifo", skip_serializing_if = "Option::is_none")]
    pub fifo: Option<bool>,
    /// Seconds a received message stays hidden (0..=43200).
    #[serde(
        rename = "sqs_visibility_timeout_s",
        skip_serializing_if = "Option::is_none"
    )]
    pub visibility_timeout_s: Option<u32>,
    /// Seconds a message is retained (60..=1209600).
    #[serde(rename = "sqs_retention_s", skip_serializing_if = "Option::is_none")]
    pub retention_s: Option<u32>,
    /// Long-poll wait in seconds (0..=20).
    #[serde(rename = "sqs_receive_wait_s", skip_serializing_if = "Option::is_none")]
    pub receive_wait_s: Option<u32>,
    /// Dead-letter queue name; needs `sqs_max_receive`.
    #[serde(rename = "sqs_dlq", skip_serializing_if = "Option::is_none")]
    pub dlq: Option<String>,
    /// Receives before a message moves to `sqs_dlq` (1..=1000).
    #[serde(rename = "sqs_max_receive", skip_serializing_if = "Option::is_none")]
    pub max_receive: Option<u32>,
    /// SQS-managed encryption. Only `true` is supported.
    #[serde(rename = "sqs_sse", skip_serializing_if = "Option::is_none")]
    pub sse: Option<bool>,
    /// Queue tags.
    #[serde(
        rename = "sqs_tags",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub tags: BTreeMap<String, String>,
}
