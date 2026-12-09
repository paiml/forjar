//! FJ-SERVERLESS-001 W16: deterministic, pure-Rust local queue core with DLQ redrive & replay.
//!
//! Pure logical-clock state machine (`now_s: u64` passed explicitly) supporting Standard
//! and FIFO queues, visibility timeouts, per-group head-of-line ordering, 300s FIFO
//! deduplication, atomic dead-letter redrive on delivery exhaustion, and DLQ replay.

#[path = "local_queue_types.rs"]
mod types;

pub mod sqs_front;

pub use types::{
    DeadLetterMetadata, NackOutcome, QueueConfig, QueueError, QueueSnapshot, QueueStats,
    ReceivedMessage, ReplayOutcome, SendOutcome, SendRequest, DEFAULT_DEDUP_WINDOW_S,
    DEFAULT_MAX_DELIVERIES, DEFAULT_VISIBILITY_TIMEOUT_S,
};

use std::collections::{BTreeMap, BTreeSet};
use types::{
    build_dlq_meta, find_in_flight, into_dlq_message, new_stored_message, to_received,
    validate_send_request, DedupEntry, InFlight, QueueState, StoredMessage,
};

/// Deterministic in-memory local queue broker managing standard, FIFO, and dead-letter queues.
#[derive(Debug, Default)]
pub struct LocalQueueBroker {
    queues: BTreeMap<String, QueueState>,
    next_msg_seq: u64,
    next_receipt_seq: u64,
}

impl LocalQueueBroker {
    /// Create an empty broker with deterministic ID counters starting at 1.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create and register a queue after validating its configuration.
    pub fn create_queue(&mut self, config: QueueConfig) -> Result<(), QueueError> {
        config.validate()?;
        if self.queues.contains_key(&config.name) {
            return Err(QueueError::DuplicateQueue(config.name));
        }
        if let Some(ref dlq_name) = config.dead_letter_queue {
            let dlq = self
                .queues
                .get(dlq_name)
                .ok_or_else(|| QueueError::QueueNotFound(dlq_name.clone()))?;
            if dlq.config.fifo != config.fifo {
                return Err(QueueError::InvalidConfig(format!(
                    "dead_letter_queue '{dlq_name}' fifo={} must match source fifo={}",
                    dlq.config.fifo, config.fifo
                )));
            }
        }
        self.queues
            .insert(config.name.clone(), QueueState::new(config));
        Ok(())
    }

    /// Return registered queue names in deterministic lexical order.
    pub fn queue_names(&self) -> Vec<&str> {
        self.queues.keys().map(String::as_str).collect()
    }

    /// Return the configuration for a registered queue.
    pub fn queue_config(&self, queue: &str) -> Result<&QueueConfig, QueueError> {
        Ok(&self.require_queue(queue)?.config)
    }

    fn next_message_id(&mut self) -> String {
        self.next_msg_seq += 1;
        format!("msg-{:08}", self.next_msg_seq)
    }

    fn next_receipt_handle(&mut self) -> String {
        self.next_receipt_seq += 1;
        format!("rcpt-{:08}", self.next_receipt_seq)
    }

    fn require_queue(&self, name: &str) -> Result<&QueueState, QueueError> {
        self.queues
            .get(name)
            .ok_or_else(|| QueueError::QueueNotFound(name.into()))
    }

    fn require_queue_mut(&mut self, name: &str) -> Result<&mut QueueState, QueueError> {
        self.queues
            .get_mut(name)
            .ok_or_else(|| QueueError::QueueNotFound(name.into()))
    }

    /// Enqueue a message onto `queue` at logical time `now_s`.
    pub fn send(
        &mut self,
        queue: &str,
        req: SendRequest,
        now_s: u64,
    ) -> Result<SendOutcome, QueueError> {
        let fifo = self.require_queue(queue)?.config.fifo;
        validate_send_request(queue, fifo, &req)?;

        if fifo {
            if let Some(ref dedup_id) = req.dedup_id {
                let q = self.require_queue_mut(queue)?;
                if let Some(existing_id) = q.lookup_active_dedup(dedup_id, now_s) {
                    return Ok(SendOutcome {
                        message_id: existing_id,
                        deduplicated: true,
                    });
                }
            }
        }

        let message_id = self.next_message_id();
        let q = self.require_queue_mut(queue)?;
        if fifo {
            if let Some(dedup_id) = req.dedup_id.clone() {
                q.dedup.insert(
                    dedup_id,
                    DedupEntry {
                        message_id: message_id.clone(),
                        recorded_at_s: now_s,
                    },
                );
            }
        }
        q.messages.push(new_stored_message(&message_id, req, now_s));
        Ok(SendOutcome {
            message_id,
            deduplicated: false,
        })
    }

    /// Expire timed-out in-flight leases on `queue` at `now_s`, redriving exhausted
    /// messages atomically to the configured dead-letter queue.
    pub fn sweep_expired(
        &mut self,
        queue: &str,
        now_s: u64,
    ) -> Result<Vec<DeadLetterMetadata>, QueueError> {
        let dlq_name = self.validate_sweep_target(queue, now_s)?;
        let (redriven, to_dlq) = drain_expired_for_dlq(
            queue,
            self.require_queue_mut(queue)?,
            dlq_name.is_some(),
            now_s,
        );
        if let Some(dlq) = dlq_name {
            if !to_dlq.is_empty() {
                self.require_queue_mut(&dlq)?.messages.extend(to_dlq);
            }
        }
        Ok(redriven)
    }

    fn validate_sweep_target(&self, queue: &str, now_s: u64) -> Result<Option<String>, QueueError> {
        let q = self.require_queue(queue)?;
        let dlq_name = q.config.dead_letter_queue.clone();
        if q.has_exhausted_expired(now_s) {
            if let Some(ref dlq) = dlq_name {
                self.require_queue(dlq)?;
            }
        }
        Ok(dlq_name)
    }

    /// Receive up to `max_messages` ready messages from `queue` at logical time `now_s`.
    pub fn receive(
        &mut self,
        queue: &str,
        max_messages: usize,
        now_s: u64,
    ) -> Result<Vec<ReceivedMessage>, QueueError> {
        self.sweep_expired(queue, now_s)?;
        if max_messages == 0 {
            return Ok(Vec::new());
        }
        let q = self.require_queue(queue)?;
        let vis_timeout = q.config.visibility_timeout_s;
        let mut blocked = q.blocked_groups(now_s);
        let indices = select_deliverable_indices(
            &q.messages,
            q.config.fifo,
            max_messages,
            now_s,
            &mut blocked,
        );
        let handles: Vec<String> = (0..indices.len())
            .map(|_| self.next_receipt_handle())
            .collect();
        let q = self.require_queue_mut(queue)?;
        let visible_at = now_s.saturating_add(vis_timeout);
        Ok(lease_selected_messages(
            &mut q.messages,
            indices,
            handles,
            visible_at,
        ))
    }

    /// Acknowledge and permanently delete a message by its active `receipt_handle`.
    pub fn ack(&mut self, queue: &str, receipt_handle: &str, now_s: u64) -> Result<(), QueueError> {
        self.sweep_expired(queue, now_s)?;
        let q = self.require_queue_mut(queue)?;
        let pos = find_in_flight(&q.messages, receipt_handle)?;
        q.messages.remove(pos);
        Ok(())
    }

    /// Update the visibility timeout of an active in-flight message lease.
    pub fn change_visibility(
        &mut self,
        q: &str,
        h: &str,
        timeout_s: u64,
        now_s: u64,
    ) -> Result<(), QueueError> {
        self.sweep_expired(q, now_s)?;
        let st = self.require_queue_mut(q)?;
        let pos = find_in_flight(&st.messages, h)?;
        let msg = &mut st.messages[pos];
        msg.visible_at_s = now_s.saturating_add(timeout_s);
        msg.in_flight = (timeout_s > 0).then(|| InFlight {
            receipt_handle: h.into(),
            visible_at_s: msg.visible_at_s,
        });
        Ok(())
    }

    /// Explicitly nack an in-flight message, making it immediately visible or redriving it to DLQ.
    pub fn nack(
        &mut self,
        queue: &str,
        receipt_handle: &str,
        now_s: u64,
    ) -> Result<NackOutcome, QueueError> {
        self.sweep_expired(queue, now_s)?;
        let (pos, dlq_target) = self.plan_nack(queue, receipt_handle)?;
        if let Some(dlq) = dlq_target {
            let msg = self.require_queue_mut(queue)?.messages.remove(pos);
            let meta = build_dlq_meta(queue, &msg, now_s);
            let dlq_msg = into_dlq_message(msg, meta.clone(), now_s);
            self.require_queue_mut(&dlq)?.messages.push(dlq_msg);
            return Ok(NackOutcome::DeadLettered(meta));
        }
        let msg = &mut self.require_queue_mut(queue)?.messages[pos];
        msg.in_flight = None;
        msg.visible_at_s = now_s;
        Ok(NackOutcome::Requeued)
    }

    fn plan_nack(
        &self,
        queue: &str,
        receipt_handle: &str,
    ) -> Result<(usize, Option<String>), QueueError> {
        let q = self.require_queue(queue)?;
        let pos = find_in_flight(&q.messages, receipt_handle)?;
        let exhausted = q.messages[pos].receive_count >= q.config.max_deliveries;
        let dlq_target = if exhausted {
            q.config.dead_letter_queue.clone()
        } else {
            None
        };
        if let Some(ref dlq) = dlq_target {
            self.require_queue(dlq)?;
        }
        Ok((pos, dlq_target))
    }

    /// Replay up to `limit` ready messages from `dlq_name` back into `target_queue`.
    pub fn replay_dlq(
        &mut self,
        dlq_name: &str,
        target_queue: &str,
        limit: usize,
        now_s: u64,
    ) -> Result<ReplayOutcome, QueueError> {
        if dlq_name == target_queue {
            return Err(QueueError::InvalidReplay(
                "dlq and target queue must differ".into(),
            ));
        }
        self.require_queue(dlq_name)?;
        let target_fifo = self.require_queue(target_queue)?.config.fifo;
        self.sweep_expired(dlq_name, now_s)?;

        let pick_set = collect_replay_indices(
            &self.require_queue(dlq_name)?.messages,
            target_queue,
            target_fifo,
            limit,
            now_s,
        )?;
        let (replayed_msgs, remaining_in_dlq) =
            extract_replay_messages(self.require_queue_mut(dlq_name)?, &pick_set, now_s);
        let replayed = replayed_msgs.len();
        self.require_queue_mut(target_queue)?
            .messages
            .extend(replayed_msgs);
        Ok(ReplayOutcome {
            replayed,
            remaining_in_dlq,
        })
    }

    /// Return ready and in-flight counts for `queue` after expiring timed-out leases.
    pub fn stats(&mut self, queue: &str, now_s: u64) -> Result<QueueStats, QueueError> {
        self.sweep_expired(queue, now_s)?;
        let q = self.require_queue(queue)?;
        let in_flight = q.messages.iter().filter(|m| m.in_flight.is_some()).count();
        let total = q.messages.len();
        Ok(QueueStats {
            ready: total - in_flight,
            in_flight,
            total,
        })
    }

    /// Return ordered lists of ready and in-flight message IDs for `queue`.
    pub fn snapshot(&mut self, queue: &str, now_s: u64) -> Result<QueueSnapshot, QueueError> {
        self.sweep_expired(queue, now_s)?;
        let q = self.require_queue(queue)?;
        let mut ready_ids = Vec::new();
        let mut in_flight_ids = Vec::new();
        for m in &q.messages {
            if m.in_flight.is_some() {
                in_flight_ids.push(m.message_id.clone());
            } else {
                ready_ids.push(m.message_id.clone());
            }
        }
        Ok(QueueSnapshot {
            ready_ids,
            in_flight_ids,
        })
    }
}

fn drain_expired_for_dlq(
    queue: &str,
    q: &mut QueueState,
    has_dlq: bool,
    now_s: u64,
) -> (Vec<DeadLetterMetadata>, Vec<StoredMessage>) {
    let max_deliveries = q.config.max_deliveries;
    let mut redriven = Vec::new();
    let mut to_dlq = Vec::new();
    let mut retained = Vec::with_capacity(q.messages.len());
    for mut msg in q.messages.drain(..) {
        let expired = msg
            .in_flight
            .as_ref()
            .is_some_and(|f| f.visible_at_s <= now_s);
        if expired {
            msg.in_flight = None;
            msg.visible_at_s = now_s;
            if msg.receive_count >= max_deliveries && has_dlq {
                let meta = build_dlq_meta(queue, &msg, now_s);
                redriven.push(meta.clone());
                to_dlq.push(into_dlq_message(msg, meta, now_s));
                continue;
            }
        }
        retained.push(msg);
    }
    q.messages = retained;
    (redriven, to_dlq)
}

fn can_deliver_message(
    msg: &StoredMessage,
    fifo: bool,
    now_s: u64,
    blocked: &mut BTreeSet<String>,
) -> bool {
    if msg.in_flight.is_some() || msg.visible_at_s > now_s {
        return false;
    }
    if !fifo {
        return true;
    }
    let Some(group) = &msg.group_id else {
        return true;
    };
    blocked.insert(group.clone())
}

fn select_deliverable_indices(
    messages: &[StoredMessage],
    fifo: bool,
    max_messages: usize,
    now_s: u64,
    blocked: &mut BTreeSet<String>,
) -> Vec<usize> {
    let mut picked = Vec::new();
    for (idx, msg) in messages.iter().enumerate() {
        if picked.len() >= max_messages {
            break;
        }
        if can_deliver_message(msg, fifo, now_s, blocked) {
            picked.push(idx);
        }
    }
    picked
}

fn lease_selected_messages(
    messages: &mut [StoredMessage],
    indices: Vec<usize>,
    handles: Vec<String>,
    visible_at: u64,
) -> Vec<ReceivedMessage> {
    let mut out = Vec::with_capacity(indices.len());
    for (idx, handle) in indices.into_iter().zip(handles) {
        let msg = &mut messages[idx];
        msg.receive_count = msg.receive_count.saturating_add(1);
        msg.visible_at_s = visible_at;
        msg.in_flight = Some(InFlight {
            receipt_handle: handle.clone(),
            visible_at_s: visible_at,
        });
        out.push(to_received(msg, handle));
    }
    out
}

fn collect_replay_indices(
    messages: &[StoredMessage],
    target_queue: &str,
    target_fifo: bool,
    limit: usize,
    now_s: u64,
) -> Result<BTreeSet<usize>, QueueError> {
    let picked: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| m.in_flight.is_none() && m.visible_at_s <= now_s)
        .take(limit)
        .map(|(i, _)| i)
        .collect();
    if target_fifo {
        for &idx in &picked {
            let valid = messages[idx]
                .group_id
                .as_deref()
                .is_some_and(|g| !g.trim().is_empty());
            if !valid {
                return Err(QueueError::MissingGroupId(target_queue.into()));
            }
        }
    }
    Ok(picked.into_iter().collect())
}

fn extract_replay_messages(
    dlq: &mut QueueState,
    pick_set: &BTreeSet<usize>,
    now_s: u64,
) -> (Vec<StoredMessage>, usize) {
    let mut replayed = Vec::with_capacity(pick_set.len());
    let mut remaining = Vec::with_capacity(dlq.messages.len().saturating_sub(pick_set.len()));
    for (idx, mut msg) in dlq.messages.drain(..).enumerate() {
        if pick_set.contains(&idx) {
            msg.receive_count = 0;
            msg.in_flight = None;
            msg.visible_at_s = now_s;
            msg.dead_letter = None;
            replayed.push(msg);
        } else {
            remaining.push(msg);
        }
    }
    let rem_len = remaining.len();
    dlq.messages = remaining;
    (replayed, rem_len)
}

#[cfg(test)]
#[path = "local_queue_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "local_queue_strict_tests.rs"]
mod strict_tests;
