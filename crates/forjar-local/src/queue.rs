//! In-memory queue core (FJ-SERVERLESS-001 section 5.2), W16a.
//!
//! - Delivery is FIFO by send order (message ids are assigned in send order).
//! - `receive` hides the delivered message for `visibility_timeout_ms`.
//! - Every delivery issues a fresh receipt handle; only the latest handle for a
//!   message can delete it or change its visibility.

use std::collections::BTreeMap;
use std::fmt;

pub type MessageId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueueConfig {
    pub visibility_timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueError {
    /// The handle is not the latest one issued for its message (or the message is gone).
    InvalidReceipt,
}

impl fmt::Display for QueueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "receipt handle is not valid for this message")
    }
}

impl std::error::Error for QueueError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReceiptHandle {
    message: MessageId,
    token: u64,
}

impl ReceiptHandle {
    pub fn message_id(&self) -> MessageId {
        self.message
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    pub receipt: ReceiptHandle,
    pub body: String,
    /// Lifetime receive count of the message, including this delivery.
    pub receive_count: u32,
}

#[derive(Debug, Clone)]
struct Entry {
    body: String,
    receive_count: u32,
    visible_at: u64,
    /// Token of the latest receipt handle, if the message was ever delivered.
    token: Option<u64>,
}

#[derive(Debug)]
pub struct LocalQueue {
    config: QueueConfig,
    next_message: MessageId,
    next_token: u64,
    live: BTreeMap<MessageId, Entry>,
}

impl LocalQueue {
    pub fn new(config: QueueConfig) -> Self {
        Self {
            config,
            next_message: 0,
            next_token: 0,
            live: BTreeMap::new(),
        }
    }

    /// Number of live messages, visible or in flight.
    pub fn len(&self) -> usize {
        self.live.len()
    }

    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    pub fn live_ids(&self) -> Vec<MessageId> {
        self.live.keys().copied().collect()
    }

    pub fn send(&mut self, body: impl Into<String>, now: u64) -> MessageId {
        let id = self.next_message;
        self.next_message += 1;
        self.live.insert(
            id,
            Entry {
                body: body.into(),
                receive_count: 0,
                visible_at: now,
                token: None,
            },
        );
        id
    }

    /// Deliver up to `max` visible messages in send order.
    pub fn receive(&mut self, now: u64, max: usize) -> Vec<Delivery> {
        let mut out = Vec::new();
        for (&id, entry) in self.live.iter_mut() {
            if out.len() >= max {
                break;
            }
            if entry.visible_at > now {
                continue;
            }
            let token = self.next_token;
            self.next_token += 1;
            entry.receive_count += 1;
            entry.token = Some(token);
            entry.visible_at = now.saturating_add(self.config.visibility_timeout_ms);
            out.push(Delivery {
                receipt: ReceiptHandle { message: id, token },
                body: entry.body.clone(),
                receive_count: entry.receive_count,
            });
        }
        out
    }

    /// Delete a message. Only the latest receipt handle for it is accepted.
    pub fn delete(&mut self, receipt: ReceiptHandle) -> Result<(), QueueError> {
        if !self.is_current(receipt) {
            return Err(QueueError::InvalidReceipt);
        }
        self.live.remove(&receipt.message);
        Ok(())
    }

    /// Set the visibility window to `timeout_ms` counted from `now`. Zero makes it visible now.
    pub fn change_visibility(
        &mut self,
        receipt: ReceiptHandle,
        timeout_ms: u64,
        now: u64,
    ) -> Result<(), QueueError> {
        if !self.is_current(receipt) {
            return Err(QueueError::InvalidReceipt);
        }
        if let Some(entry) = self.live.get_mut(&receipt.message) {
            entry.visible_at = now.saturating_add(timeout_ms);
        }
        Ok(())
    }

    fn is_current(&self, receipt: ReceiptHandle) -> bool {
        self.live
            .get(&receipt.message)
            .is_some_and(|entry| entry.token == Some(receipt.token))
    }
}
