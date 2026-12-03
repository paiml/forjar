//! Property tests for the queue core (FJ-SERVERLESS-001 W16).
//!
//! The model checks what the spec promises: one visibility window per
//! delivery, receive counts that only grow, no message lost or duplicated, and
//! DLQ redrive that returns each dead letter exactly once.

use forjar_local::{LocalQueue, MessageId, QueueConfig, QueueError, ReceiptHandle};
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
enum Op {
    Send,
    Receive(usize),
    /// Index into the receipts handed out so far (may be stale).
    Delete(usize),
    /// Change visibility of a handed-out receipt to this many ms from now.
    Extend(usize, u64),
    Advance(u64),
    Redrive,
}

fn op_strategy() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => Just(Op::Send),
        4 => (1usize..=3).prop_map(Op::Receive),
        3 => any::<usize>().prop_map(Op::Delete),
        1 => (any::<usize>(), 0u64..500).prop_map(|(i, t)| Op::Extend(i, t)),
        3 => (0u64..400).prop_map(Op::Advance),
        1 => Just(Op::Redrive),
    ]
}

struct Model {
    cfg: QueueConfig,
    sent: usize,
    deleted: BTreeSet<MessageId>,
    /// Latest receipt per message; absent once deleted or dead-lettered.
    current: BTreeMap<MessageId, ReceiptHandle>,
    /// End of the current visibility window per message.
    window_end: BTreeMap<MessageId, u64>,
    /// Last observed lifetime receive count per message.
    last_count: BTreeMap<MessageId, u32>,
    /// Every receipt ever handed out, in order, possibly stale.
    handed_out: Vec<ReceiptHandle>,
}

impl Model {
    fn new(cfg: QueueConfig) -> Self {
        Self {
            cfg,
            sent: 0,
            deleted: BTreeSet::new(),
            current: BTreeMap::new(),
            window_end: BTreeMap::new(),
            last_count: BTreeMap::new(),
            handed_out: Vec::new(),
        }
    }

    /// Checks a delivery against the window and receive-count model, then records it.
    fn record_delivery(
        &mut self,
        d: &forjar_local::Delivery,
        now: u64,
    ) -> Result<(), TestCaseError> {
        let id = d.receipt.message_id();
        if let Some(&end) = self.window_end.get(&id) {
            prop_assert!(
                now >= end,
                "msg {id} delivered at {now} inside window ending {end}"
            );
        }
        self.window_end
            .insert(id, now.saturating_add(self.cfg.visibility_timeout_ms));
        let prev = self.last_count.get(&id).copied().unwrap_or(0);
        prop_assert_eq!(d.receive_count, prev + 1);
        self.last_count.insert(id, d.receive_count);
        self.current.insert(id, d.receipt);
        self.handed_out.push(d.receipt);
        Ok(())
    }
}

fn pick(receipts: &[ReceiptHandle], i: usize) -> Option<ReceiptHandle> {
    (!receipts.is_empty()).then(|| receipts[i % receipts.len()])
}

fn apply_receive(
    q: &mut LocalQueue,
    m: &mut Model,
    max: usize,
    now: u64,
) -> Result<(), TestCaseError> {
    let got = q.receive(now, max);
    prop_assert!(got.len() <= max);
    let live = q.live_ids();
    for d in &got {
        m.record_delivery(d, now)?;
        prop_assert!(
            live.contains(&d.receipt.message_id()),
            "delivered message is not live"
        );
    }
    for dl in q.dead_letters() {
        m.current.remove(&dl.message);
    }
    Ok(())
}

fn apply_delete(q: &mut LocalQueue, m: &mut Model, i: usize) -> Result<(), TestCaseError> {
    let Some(r) = pick(&m.handed_out, i) else {
        return Ok(());
    };
    let id = r.message_id();
    let valid = m.current.get(&id) == Some(&r);
    let res = q.delete(r);
    if !valid {
        prop_assert_eq!(res, Err(QueueError::InvalidReceipt));
        return Ok(());
    }
    prop_assert!(res.is_ok(), "valid receipt for {id} refused");
    m.current.remove(&id);
    prop_assert!(m.deleted.insert(id), "msg {id} deleted twice");
    Ok(())
}

fn apply_extend(
    q: &mut LocalQueue,
    m: &mut Model,
    i: usize,
    t: u64,
    now: u64,
) -> Result<(), TestCaseError> {
    let Some(r) = pick(&m.handed_out, i) else {
        return Ok(());
    };
    let id = r.message_id();
    let valid = m.current.get(&id) == Some(&r);
    let res = q.change_visibility(r, t, now);
    if !valid {
        prop_assert_eq!(res, Err(QueueError::InvalidReceipt));
        return Ok(());
    }
    prop_assert!(res.is_ok());
    m.window_end.insert(id, now.saturating_add(t));
    Ok(())
}

fn apply_redrive(q: &mut LocalQueue, now: u64) -> Result<(), TestCaseError> {
    let before: BTreeSet<MessageId> = q.dead_letters().map(|d| d.message).collect();
    prop_assert_eq!(q.redrive(now), before.len());
    prop_assert_eq!(q.dead_letter_count(), 0);
    let live: BTreeSet<MessageId> = q.live_ids().into_iter().collect();
    prop_assert!(before.is_subset(&live));
    // Exactly once: a second redrive finds nothing to move.
    prop_assert_eq!(q.redrive(now), 0);
    Ok(())
}

/// No loss, no duplication: every sent message is live, dead, or deleted, exactly one.
fn check_invariants(q: &LocalQueue, m: &Model) -> Result<(), TestCaseError> {
    let live = q.live_ids();
    prop_assert_eq!(live.len(), q.len());
    prop_assert_eq!(q.len() + q.dead_letter_count() + m.deleted.len(), m.sent);
    for d in q.dead_letters() {
        prop_assert!(!live.contains(&d.message));
        prop_assert!(!m.deleted.contains(&d.message));
    }
    for id in &live {
        prop_assert!(!m.deleted.contains(id));
    }
    Ok(())
}

/// Workers delete every delivery except every third message, which is abandoned
/// and must reach the DLQ. Afterwards nothing may be live.
fn drain(q: &mut LocalQueue, m: &mut Model, mut now: u64) -> Result<(), TestCaseError> {
    let latest_window = m.window_end.values().copied().max().unwrap_or(now);
    now = now.max(latest_window).saturating_add(1);
    let rounds = 4 * m.cfg.max_receive_count as usize + 8;
    for _ in 0..rounds {
        if q.is_empty() {
            break;
        }
        for d in q.receive(now, usize::MAX) {
            let id = d.receipt.message_id();
            if id % 3 == 0 {
                continue;
            }
            prop_assert!(q.delete(d.receipt).is_ok());
            prop_assert!(m.deleted.insert(id));
        }
        now = now
            .saturating_add(m.cfg.visibility_timeout_ms)
            .saturating_add(1);
    }
    prop_assert!(q.is_empty(), "queue not drained after {rounds} rounds");
    Ok(())
}

fn run_model(ops: &[Op], cfg: QueueConfig) -> Result<(), TestCaseError> {
    let mut q = LocalQueue::new(cfg).map_err(|e| TestCaseError::fail(e.to_string()))?;
    let mut m = Model::new(cfg);
    let mut now = 0u64;
    for op in ops {
        match *op {
            Op::Send => {
                let id = q.send(format!("m{}", m.sent), now);
                prop_assert_eq!(id as usize, m.sent);
                m.sent += 1;
            }
            Op::Receive(max) => apply_receive(&mut q, &mut m, max, now)?,
            Op::Delete(i) => apply_delete(&mut q, &mut m, i)?,
            Op::Extend(i, t) => apply_extend(&mut q, &mut m, i, t, now)?,
            Op::Advance(dt) => now = now.saturating_add(dt),
            Op::Redrive => apply_redrive(&mut q, now)?,
        }
        check_invariants(&q, &m)?;
    }
    drain(&mut q, &mut m, now)?;

    // Eventually: every sent message is deleted or dead-lettered, never both.
    let dead: BTreeSet<MessageId> = q.dead_letters().map(|d| d.message).collect();
    prop_assert!(m.deleted.is_disjoint(&dead));
    let mut all = m.deleted.clone();
    all.extend(dead);
    let expected: BTreeSet<MessageId> = (0..m.sent as MessageId).collect();
    prop_assert_eq!(all, expected);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn queue_model_holds_under_random_operations(
        ops in prop::collection::vec(op_strategy(), 0..200),
        timeout in 1u64..300,
        max in 1u32..=4,
    ) {
        run_model(&ops, QueueConfig { visibility_timeout_ms: timeout, max_receive_count: max })?;
    }

    #[test]
    fn redrive_returns_each_dead_letter_exactly_once(n in 1usize..40, max in 1u32..=4) {
        let cfg = QueueConfig { visibility_timeout_ms: 10, max_receive_count: max };
        let mut q = LocalQueue::new(cfg).unwrap();
        for i in 0..n {
            q.send(i.to_string(), 0);
        }
        let mut now = 0u64;
        for _ in 0..max {
            prop_assert_eq!(q.receive(now, usize::MAX).len(), n);
            now += 11;
        }
        prop_assert!(q.receive(now, usize::MAX).is_empty());
        prop_assert_eq!(q.dead_letter_count(), n);
        let dead: BTreeSet<MessageId> = q.dead_letters().map(|d| d.message).collect();

        prop_assert_eq!(q.redrive(now), n);
        prop_assert_eq!(q.redrive(now), 0);
        let replayed = q.receive(now, usize::MAX);
        let ids: BTreeSet<MessageId> = replayed.iter().map(|d| d.receipt.message_id()).collect();
        prop_assert_eq!(replayed.len(), n);
        prop_assert_eq!(ids, dead);
        for d in &replayed {
            prop_assert_eq!(d.receive_count, max + 1);
        }
    }
}
