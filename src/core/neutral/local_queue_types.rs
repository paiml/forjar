//! Typed configuration, payloads, outcomes, internal storage records, and error taxonomy for W16 local queues.

use crate::core::error::ForjarError;
use crate::core::types::neutral_types::QueueSpec;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Default visibility timeout in seconds for local queues.
pub const DEFAULT_VISIBILITY_TIMEOUT_S: u64 = 30;
/// Default maximum delivery attempts before dead-lettering.
pub const DEFAULT_MAX_DELIVERIES: u32 = 5;
/// Default FIFO deduplication window in seconds (SQS-compatible 5 minutes).
pub const DEFAULT_DEDUP_WINDOW_S: u64 = 300;

/// Typed local queue error taxonomy (zero untyped `String` errors).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueError {
    InvalidConfig(String),
    DuplicateQueue(String),
    QueueNotFound(String),
    MissingGroupId(String),
    InvalidDedupId(String),
    InvalidReceiptHandle(String),
    InvalidReplay(String),
}

impl fmt::Display for QueueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(m) => write!(f, "invalid queue config: {m}"),
            Self::DuplicateQueue(q) => write!(f, "queue '{q}' already exists"),
            Self::QueueNotFound(q) => write!(f, "queue '{q}' not found"),
            Self::MissingGroupId(q) => write!(f, "fifo queue '{q}' requires non-empty group_id"),
            Self::InvalidDedupId(q) => write!(f, "queue '{q}' received empty dedup_id"),
            Self::InvalidReceiptHandle(h) => write!(f, "invalid or expired receipt handle '{h}'"),
            Self::InvalidReplay(m) => write!(f, "invalid dlq replay: {m}"),
        }
    }
}

impl std::error::Error for QueueError {}

impl From<QueueError> for ForjarError {
    fn from(err: QueueError) -> Self {
        ForjarError::validation(err.to_string())
    }
}

/// Configuration for a local queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueConfig {
    pub name: String,
    pub fifo: bool,
    pub visibility_timeout_s: u64,
    pub max_deliveries: u32,
    pub dead_letter_queue: Option<String>,
    pub dedup_window_s: u64,
}

impl QueueConfig {
    /// Create a standard queue configuration with sensible defaults.
    pub fn standard(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            fifo: false,
            visibility_timeout_s: DEFAULT_VISIBILITY_TIMEOUT_S,
            max_deliveries: DEFAULT_MAX_DELIVERIES,
            dead_letter_queue: None,
            dedup_window_s: DEFAULT_DEDUP_WINDOW_S,
        }
    }

    /// Create a FIFO queue configuration with sensible defaults.
    pub fn fifo(name: impl Into<String>) -> Self {
        Self {
            fifo: true,
            ..Self::standard(name)
        }
    }

    /// Build a [`QueueConfig`] from a neutral [`QueueSpec`].
    pub fn from_spec(spec: &QueueSpec) -> Result<Self, QueueError> {
        let name = spec
            .queue_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .ok_or_else(|| QueueError::InvalidConfig("queue_name is required".into()))?;
        let cfg = Self {
            name,
            fifo: spec.queue_ordered.unwrap_or(false),
            visibility_timeout_s: u64::from(
                spec.queue_ack_timeout_s
                    .unwrap_or(DEFAULT_VISIBILITY_TIMEOUT_S as u32),
            ),
            max_deliveries: spec.queue_max_deliveries.unwrap_or(DEFAULT_MAX_DELIVERIES),
            dead_letter_queue: spec.queue_dead_letter.clone(),
            dedup_window_s: DEFAULT_DEDUP_WINDOW_S,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// Validate queue configuration invariants.
    pub fn validate(&self) -> Result<(), QueueError> {
        if self.name.is_empty() || self.name.trim() != self.name {
            return Err(QueueError::InvalidConfig(
                "queue name must be non-empty and untrimmed-free".into(),
            ));
        }
        if self.visibility_timeout_s == 0 {
            return Err(QueueError::InvalidConfig(
                "visibility_timeout_s must be >= 1".into(),
            ));
        }
        if self.max_deliveries == 0 {
            return Err(QueueError::InvalidConfig(
                "max_deliveries must be >= 1".into(),
            ));
        }
        if let Some(dlq) = &self.dead_letter_queue {
            if dlq.is_empty() || dlq.trim() != dlq || dlq == &self.name {
                return Err(QueueError::InvalidConfig(
                    "dead_letter_queue must be a distinct non-empty queue name".into(),
                ));
            }
        }
        Ok(())
    }
}

/// Request payload for enqueuing a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendRequest {
    pub body: String,
    pub group_id: Option<String>,
    pub dedup_id: Option<String>,
}

impl SendRequest {
    /// Build a send request with the given payload body.
    pub fn new(body: impl Into<String>) -> Self {
        Self {
            body: body.into(),
            group_id: None,
            dedup_id: None,
        }
    }

    /// Attach a FIFO message group identifier.
    pub fn with_group(mut self, group_id: impl Into<String>) -> Self {
        self.group_id = Some(group_id.into());
        self
    }

    /// Attach a FIFO deduplication identifier.
    pub fn with_dedup(mut self, dedup_id: impl Into<String>) -> Self {
        self.dedup_id = Some(dedup_id.into());
        self
    }
}

/// Result of a send operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendOutcome {
    pub message_id: String,
    pub deduplicated: bool,
}

/// Provenance attached to a message moved to a dead-letter queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeadLetterMetadata {
    pub source_queue: String,
    pub original_message_id: String,
    pub delivery_count: u32,
    pub moved_at_s: u64,
}

/// Message lease returned by receive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceivedMessage {
    pub message_id: String,
    pub receipt_handle: String,
    pub body: String,
    pub group_id: Option<String>,
    pub receive_count: u32,
    pub enqueued_at_s: u64,
    pub visible_at_s: u64,
    pub dead_letter: Option<DeadLetterMetadata>,
}

/// Result of explicitly nacking an in-flight message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NackOutcome {
    Requeued,
    DeadLettered(DeadLetterMetadata),
}

/// Result of replaying messages from a DLQ back into a target queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplayOutcome {
    pub replayed: usize,
    pub remaining_in_dlq: usize,
}

/// Point-in-time counts of ready and in-flight messages in a queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueStats {
    pub ready: usize,
    pub in_flight: usize,
    pub total: usize,
}

/// Point-in-time message ID snapshot for conservation assertions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueSnapshot {
    pub ready_ids: Vec<String>,
    pub in_flight_ids: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct InFlight {
    pub(super) receipt_handle: String,
    pub(super) visible_at_s: u64,
}

#[derive(Debug, Clone)]
pub(super) struct StoredMessage {
    pub(super) message_id: String,
    pub(super) body: String,
    pub(super) group_id: Option<String>,
    pub(super) receive_count: u32,
    pub(super) enqueued_at_s: u64,
    pub(super) visible_at_s: u64,
    pub(super) in_flight: Option<InFlight>,
    pub(super) dead_letter: Option<DeadLetterMetadata>,
}

#[derive(Debug, Clone)]
pub(super) struct DedupEntry {
    pub(super) message_id: String,
    pub(super) recorded_at_s: u64,
}

#[derive(Debug, Clone)]
pub(super) struct QueueState {
    pub(super) config: QueueConfig,
    pub(super) messages: Vec<StoredMessage>,
    pub(super) dedup: BTreeMap<String, DedupEntry>,
}

impl QueueState {
    pub(super) fn new(config: QueueConfig) -> Self {
        Self {
            config,
            messages: Vec::new(),
            dedup: BTreeMap::new(),
        }
    }

    pub(super) fn lookup_active_dedup(&mut self, dedup_id: &str, now_s: u64) -> Option<String> {
        let window = self.config.dedup_window_s;
        self.dedup
            .retain(|_, entry| now_s < entry.recorded_at_s.saturating_add(window));
        self.dedup.get(dedup_id).map(|e| e.message_id.clone())
    }

    pub(super) fn blocked_groups(&self, now_s: u64) -> BTreeSet<String> {
        self.messages
            .iter()
            .filter(|m| m.in_flight.is_some() || m.visible_at_s > now_s)
            .filter_map(|m| m.group_id.clone())
            .collect()
    }

    pub(super) fn has_exhausted_expired(&self, now_s: u64) -> bool {
        let max = self.config.max_deliveries;
        self.messages.iter().any(|m| {
            m.in_flight
                .as_ref()
                .is_some_and(|f| f.visible_at_s <= now_s)
                && m.receive_count >= max
        })
    }
}

pub(super) fn new_stored_message(message_id: &str, req: SendRequest, now_s: u64) -> StoredMessage {
    StoredMessage {
        message_id: message_id.into(),
        body: req.body,
        group_id: req.group_id,
        receive_count: 0,
        enqueued_at_s: now_s,
        visible_at_s: now_s,
        in_flight: None,
        dead_letter: None,
    }
}

pub(super) fn validate_send_request(
    queue: &str,
    fifo: bool,
    req: &SendRequest,
) -> Result<(), QueueError> {
    if fifo && req.group_id.as_deref().is_none_or(|g| g.trim().is_empty()) {
        return Err(QueueError::MissingGroupId(queue.into()));
    }
    if req.dedup_id.as_deref().is_some_and(|d| d.trim().is_empty()) {
        return Err(QueueError::InvalidDedupId(queue.into()));
    }
    Ok(())
}

pub(super) fn find_in_flight(
    messages: &[StoredMessage],
    receipt_handle: &str,
) -> Result<usize, QueueError> {
    messages
        .iter()
        .position(|m| {
            m.in_flight
                .as_ref()
                .is_some_and(|f| f.receipt_handle == receipt_handle)
        })
        .ok_or_else(|| QueueError::InvalidReceiptHandle(receipt_handle.into()))
}

pub(super) fn build_dlq_meta(
    source_queue: &str,
    msg: &StoredMessage,
    now_s: u64,
) -> DeadLetterMetadata {
    DeadLetterMetadata {
        source_queue: source_queue.into(),
        original_message_id: msg.message_id.clone(),
        delivery_count: msg.receive_count,
        moved_at_s: now_s,
    }
}

pub(super) fn into_dlq_message(
    mut msg: StoredMessage,
    meta: DeadLetterMetadata,
    now_s: u64,
) -> StoredMessage {
    msg.receive_count = 0;
    msg.in_flight = None;
    msg.visible_at_s = now_s;
    msg.dead_letter = Some(meta);
    msg
}

pub(super) fn to_received(msg: &StoredMessage, receipt_handle: String) -> ReceivedMessage {
    ReceivedMessage {
        message_id: msg.message_id.clone(),
        receipt_handle,
        body: msg.body.clone(),
        group_id: msg.group_id.clone(),
        receive_count: msg.receive_count,
        enqueued_at_s: msg.enqueued_at_s,
        visible_at_s: msg.visible_at_s,
        dead_letter: msg.dead_letter.clone(),
    }
}
