use super::*;
use crate::core::error::{ErrorClass, ForjarError};
use crate::core::types::neutral_types::QueueSpec;
use std::collections::BTreeSet;

fn mk_standard_with_dlq(max_deliveries: u32, vis_timeout: u64) -> LocalQueueBroker {
    let mut broker = LocalQueueBroker::new();
    broker
        .create_queue(QueueConfig::standard("jobs-dlq"))
        .expect("dlq");
    let mut cfg = QueueConfig::standard("jobs");
    cfg.max_deliveries = max_deliveries;
    cfg.visibility_timeout_s = vis_timeout;
    cfg.dead_letter_queue = Some("jobs-dlq".into());
    broker.create_queue(cfg).expect("jobs");
    broker
}

fn mk_fifo_with_dlq(max_deliveries: u32, vis_timeout: u64) -> LocalQueueBroker {
    let mut broker = LocalQueueBroker::new();
    broker
        .create_queue(QueueConfig::fifo("events-dlq"))
        .expect("dlq");
    let mut cfg = QueueConfig::fifo("events");
    cfg.max_deliveries = max_deliveries;
    cfg.visibility_timeout_s = vis_timeout;
    cfg.dead_letter_queue = Some("events-dlq".into());
    broker.create_queue(cfg).expect("events");
    broker
}

#[test]
fn standard_lifecycle_send_receive_visibility_ack_and_stale_receipt() {
    let mut broker = mk_standard_with_dlq(3, 30);
    let sent = broker
        .send("jobs", SendRequest::new("payload-1"), 100)
        .expect("send");
    assert!(!sent.deduplicated);

    let batch1 = broker.receive("jobs", 5, 100).expect("recv1");
    assert_eq!(batch1.len(), 1);
    let m1 = &batch1[0];
    assert_eq!(m1.message_id, sent.message_id);
    assert_eq!(m1.body, "payload-1");
    assert_eq!(m1.receive_count, 1);
    assert_eq!(m1.visible_at_s, 130);

    // Invisible while in-flight before visibility timeout expires.
    assert!(broker.receive("jobs", 5, 129).expect("hidden").is_empty());

    // Becomes visible at t = 130; old receipt handle is now expired and rejected.
    let stale_err = broker
        .ack("jobs", &m1.receipt_handle, 130)
        .expect_err("stale");
    assert_eq!(
        stale_err,
        QueueError::InvalidReceiptHandle(m1.receipt_handle.clone())
    );

    let batch2 = broker.receive("jobs", 5, 130).expect("recv2");
    assert_eq!(batch2.len(), 1);
    let m2 = &batch2[0];
    assert_eq!(m2.message_id, sent.message_id);
    assert_eq!(m2.receive_count, 2);
    assert_ne!(m2.receipt_handle, m1.receipt_handle);

    // Ack with current receipt handle deletes the message.
    broker.ack("jobs", &m2.receipt_handle, 140).expect("ack");
    assert_eq!(
        broker.stats("jobs", 140).expect("stats"),
        QueueStats {
            ready: 0,
            in_flight: 0,
            total: 0
        }
    );

    // Double ack is rejected.
    assert!(matches!(
        broker.ack("jobs", &m2.receipt_handle, 141),
        Err(QueueError::InvalidReceiptHandle(_))
    ));
}

#[test]
fn fifo_per_group_ordering_and_cross_group_concurrency() {
    let mut broker = mk_fifo_with_dlq(3, 20);

    // Missing or blank group_id is rejected on FIFO queues.
    assert_eq!(
        broker.send("events", SendRequest::new("no-group"), 10),
        Err(QueueError::MissingGroupId("events".into()))
    );
    assert_eq!(
        broker.send("events", SendRequest::new("blank").with_group("  "), 10),
        Err(QueueError::MissingGroupId("events".into()))
    );

    let a1 = broker
        .send("events", SendRequest::new("a1").with_group("repo/1"), 10)
        .expect("a1");
    let a2 = broker
        .send("events", SendRequest::new("a2").with_group("repo/1"), 11)
        .expect("a2");
    let b1 = broker
        .send("events", SendRequest::new("b1").with_group("repo/2"), 12)
        .expect("b1");

    // Receiving up to 3 messages delivers a1 and b1 concurrently, but holds a2 behind a1.
    let batch = broker.receive("events", 3, 15).expect("recv");
    let ids: Vec<&str> = batch.iter().map(|m| m.message_id.as_str()).collect();
    assert_eq!(ids, vec![a1.message_id.as_str(), b1.message_id.as_str()]);

    // While a1 is in-flight, another receive cannot deliver a2.
    assert!(broker.receive("events", 3, 20).expect("blocked").is_empty());

    // Acking a1 unlocks a2 immediately.
    broker
        .ack("events", &batch[0].receipt_handle, 21)
        .expect("ack a1");
    let next = broker.receive("events", 3, 21).expect("recv a2");
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].message_id, a2.message_id);
    assert_eq!(next[0].body, "a2");
}

#[test]
fn fifo_deduplication_window_300s() {
    let mut broker = mk_fifo_with_dlq(3, 30);

    let first = broker
        .send(
            "events",
            SendRequest::new("v1").with_group("g1").with_dedup("d-1"),
            100,
        )
        .expect("first");
    assert!(!first.deduplicated);

    // Duplicate within 300s (t = 399 < 400) returns original id without enqueuing.
    let dup = broker
        .send(
            "events",
            SendRequest::new("v1-dup")
                .with_group("g1")
                .with_dedup("d-1"),
            399,
        )
        .expect("dup");
    assert!(dup.deduplicated);
    assert_eq!(dup.message_id, first.message_id);
    assert_eq!(broker.stats("events", 399).expect("stats").total, 1);

    // At t = 400 (window elapsed), same dedup_id is accepted as a fresh message.
    let after = broker
        .send(
            "events",
            SendRequest::new("v2").with_group("g1").with_dedup("d-1"),
            400,
        )
        .expect("after");
    assert!(!after.deduplicated);
    assert_ne!(after.message_id, first.message_id);
    assert_eq!(broker.stats("events", 400).expect("stats").total, 2);

    // Empty dedup_id is rejected.
    assert_eq!(
        broker.send(
            "events",
            SendRequest::new("bad").with_group("g1").with_dedup(" "),
            401,
        ),
        Err(QueueError::InvalidDedupId("events".into()))
    );
}

#[test]
fn dlq_redrive_on_expiry_and_nack_then_replay() {
    let mut broker = mk_fifo_with_dlq(2, 10);
    let m1 = broker
        .send("events", SendRequest::new("poison-1").with_group("g1"), 0)
        .expect("m1");
    let m2 = broker
        .send("events", SendRequest::new("poison-2").with_group("g2"), 0)
        .expect("m2");

    // Delivery 1 for both messages.
    let d1 = broker.receive("events", 2, 1).expect("d1");
    assert_eq!(d1.len(), 2);

    // Nack m1 on delivery 1 -> requeued (receive_count 1 < max_deliveries 2).
    assert_eq!(
        broker.nack("events", &d1[0].receipt_handle, 2).expect("n1"),
        NackOutcome::Requeued
    );
    // Delivery 2 for m1, then nack -> atomically dead-lettered.
    let d2_m1 = broker.receive("events", 1, 2).expect("d2_m1");
    assert_eq!(d2_m1[0].message_id, m1.message_id);
    assert_eq!(d2_m1[0].receive_count, 2);
    let nack_res = broker
        .nack("events", &d2_m1[0].receipt_handle, 3)
        .expect("n2");
    assert_eq!(
        nack_res,
        NackOutcome::DeadLettered(DeadLetterMetadata {
            source_queue: "events".into(),
            original_message_id: m1.message_id.clone(),
            delivery_count: 2,
            moved_at_s: 3,
        })
    );

    // Let m2 expire at t=11 (delivery 1 -> ready), receive again (delivery 2), expire at t=21 -> DLQ.
    let d2_m2 = broker.receive("events", 2, 11).expect("d2_m2");
    assert_eq!(d2_m2.len(), 1);
    assert_eq!(d2_m2[0].message_id, m2.message_id);
    assert_eq!(d2_m2[0].receive_count, 2);
    let redriven = broker.sweep_expired("events", 21).expect("sweep");
    assert_eq!(
        redriven,
        vec![DeadLetterMetadata {
            source_queue: "events".into(),
            original_message_id: m2.message_id.clone(),
            delivery_count: 2,
            moved_at_s: 21,
        }]
    );
    assert_eq!(broker.stats("events", 21).expect("src").total, 0);
    assert_eq!(broker.stats("events-dlq", 21).expect("dlq").ready, 2);

    // Replay limit = 1 moves only m1 back with receive_count reset to 0.
    let r1 = broker
        .replay_dlq("events-dlq", "events", 1, 30)
        .expect("replay1");
    assert_eq!(
        r1,
        ReplayOutcome {
            replayed: 1,
            remaining_in_dlq: 1
        }
    );
    let replayed_recv = broker.receive("events", 2, 30).expect("recv replayed");
    assert_eq!(replayed_recv.len(), 1);
    assert_eq!(replayed_recv[0].message_id, m1.message_id);
    assert_eq!(replayed_recv[0].body, "poison-1");
    assert_eq!(replayed_recv[0].group_id.as_deref(), Some("g1"));
    assert_eq!(replayed_recv[0].receive_count, 1);
    assert!(replayed_recv[0].dead_letter.is_none());

    // Replay remaining message, then replay empty DLQ.
    let r2 = broker
        .replay_dlq("events-dlq", "events", 10, 31)
        .expect("replay2");
    assert_eq!(
        r2,
        ReplayOutcome {
            replayed: 1,
            remaining_in_dlq: 0
        }
    );
    let r3 = broker
        .replay_dlq("events-dlq", "events", 10, 32)
        .expect("replay empty");
    assert_eq!(
        r3,
        ReplayOutcome {
            replayed: 0,
            remaining_in_dlq: 0
        }
    );
}

#[test]
fn error_paths_config_spec_and_replay_validation() {
    let mut broker = mk_standard_with_dlq(2, 10);
    broker
        .create_queue(QueueConfig::fifo("fifo-target"))
        .expect("fifo");

    // Duplicate queue, self-DLQ, dangling DLQ, and FIFO/standard DLQ mismatch rejected.
    let with_dlq = |name: &str, fifo: bool, dlq: &str| {
        let mut c = if fifo {
            QueueConfig::fifo(name)
        } else {
            QueueConfig::standard(name)
        };
        c.dead_letter_queue = Some(dlq.into());
        c
    };
    assert_eq!(
        broker.create_queue(QueueConfig::standard("jobs")),
        Err(QueueError::DuplicateQueue("jobs".into()))
    );
    assert_eq!(
        broker.create_queue(with_dlq("dangling", false, "no-dlq")),
        Err(QueueError::QueueNotFound("no-dlq".into()))
    );
    for bad in [
        QueueConfig::standard(" "),
        with_dlq("loop", false, "loop"),
        with_dlq("std-bad-dlq", false, "fifo-target"),
        with_dlq("fifo-bad-dlq", true, "jobs-dlq"),
    ] {
        assert!(matches!(
            broker.create_queue(bad),
            Err(QueueError::InvalidConfig(_))
        ));
    }

    // Missing queue and invalid replay paths.
    assert_eq!(
        broker.replay_dlq("missing", "jobs", 5, 0),
        Err(QueueError::QueueNotFound("missing".into()))
    );
    assert_eq!(
        broker.replay_dlq("jobs-dlq", "missing", 5, 0),
        Err(QueueError::QueueNotFound("missing".into()))
    );
    assert!(matches!(
        broker.replay_dlq("jobs-dlq", "jobs-dlq", 5, 0),
        Err(QueueError::InvalidReplay(_))
    ));

    // Replaying a group-less message into a FIFO target fails atomically without losing it.
    broker
        .send("jobs-dlq", SendRequest::new("no-group"), 0)
        .expect("send dlq");
    assert_eq!(
        broker.replay_dlq("jobs-dlq", "fifo-target", 5, 1),
        Err(QueueError::MissingGroupId("fifo-target".into()))
    );
    assert_eq!(broker.stats("jobs-dlq", 1).expect("preserved").ready, 1);

    // QueueConfig::from_spec and ForjarError conversion.
    let spec = QueueSpec {
        queue_name: Some("gh-agents".into()),
        queue_ordered: Some(true),
        queue_ack_timeout_s: Some(180),
        queue_max_deliveries: Some(5),
        queue_dead_letter: Some("gh-agents-dlq".into()),
        ..Default::default()
    };
    let parsed = QueueConfig::from_spec(&spec).expect("from_spec");
    assert!(parsed.fifo);
    assert_eq!(parsed.visibility_timeout_s, 180);
    assert_eq!(parsed.max_deliveries, 5);
    assert_eq!(parsed.dead_letter_queue.as_deref(), Some("gh-agents-dlq"));
    assert_eq!(
        ForjarError::from(QueueError::QueueNotFound("x".into())).class(),
        ErrorClass::Validation
    );
}

fn assert_conservation(
    broker: &mut LocalQueueBroker,
    src: &str,
    dlq: &str,
    sent: &BTreeSet<String>,
    acked: &BTreeSet<String>,
    now_s: u64,
) {
    let s = broker.snapshot(src, now_s).expect("src snap");
    let d = broker.snapshot(dlq, now_s).expect("dlq snap");
    let mut seen = BTreeSet::new();
    for bucket in [
        &s.ready_ids,
        &s.in_flight_ids,
        &d.ready_ids,
        &d.in_flight_ids,
    ] {
        for id in bucket {
            assert!(seen.insert(id.clone()), "dup {id} at t={now_s}");
        }
    }
    for id in acked {
        assert!(
            seen.insert(id.clone()),
            "acked {id} still live at t={now_s}"
        );
    }
    assert_eq!(&seen, sent, "conservation violated at t={now_s}");
}

struct WorkloadState {
    broker: LocalQueueBroker,
    src: &'static str,
    dlq: &'static str,
    fifo: bool,
    sent: BTreeSet<String>,
    acked: BTreeSet<String>,
    leases: Vec<(String, String)>,
    now_s: u64,
}

impl WorkloadState {
    fn new(fifo: bool) -> Self {
        let (broker, src, dlq) = if fifo {
            (mk_fifo_with_dlq(3, 15), "events", "events-dlq")
        } else {
            (mk_standard_with_dlq(3, 15), "jobs", "jobs-dlq")
        };
        Self {
            broker,
            src,
            dlq,
            fifo,
            sent: BTreeSet::new(),
            acked: BTreeSet::new(),
            leases: Vec::new(),
            now_s: 0,
        }
    }

    fn do_send(&mut self, step: u64, rng: u64) {
        let mut req = SendRequest::new(format!("body-{step}"));
        if self.fifo {
            req = req.with_group(format!("g-{}", (rng >> 16) % 4));
            if (rng & 3) == 0 {
                req = req.with_dedup(format!("dedup-{}", (rng >> 8) % 12));
            }
        }
        let out = self.broker.send(self.src, req, self.now_s).expect("send");
        if !out.deduplicated {
            assert!(self.sent.insert(out.message_id));
        }
    }

    fn do_receive(&mut self) {
        let got = self.broker.receive(self.src, 3, self.now_s).expect("recv");
        if self.fifo {
            let mut seen_groups = BTreeSet::new();
            for m in &got {
                let g = m.group_id.as_ref().expect("fifo group");
                assert!(
                    seen_groups.insert(g.clone()),
                    "two messages from same FIFO group delivered in one batch"
                );
            }
        }
        for m in got {
            self.leases.push((m.message_id, m.receipt_handle));
        }
    }

    fn do_ack(&mut self) {
        if let Some((mid, handle)) = self.leases.pop() {
            if self.broker.ack(self.src, &handle, self.now_s).is_ok() {
                assert!(self.acked.insert(mid));
            }
        }
    }

    fn do_nack(&mut self) {
        if let Some((_, handle)) = self.leases.pop() {
            let _ = self.broker.nack(self.src, &handle, self.now_s);
        }
    }

    fn do_tick(&mut self, step: u64) {
        self.now_s += 7;
        let _ = self
            .broker
            .sweep_expired(self.src, self.now_s)
            .expect("sweep");
        if step.is_multiple_of(18) {
            let _ = self
                .broker
                .replay_dlq(self.dlq, self.src, 2, self.now_s)
                .expect("replay");
        }
    }
}

fn run_conservation_workload(fifo: bool) {
    let mut s = WorkloadState::new(fifo);
    let mut rng: u64 = if fifo { 0x5EED_F1F0 } else { 0x5EED_57D0 };
    for step in 0..240_u64 {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        match (rng >> 32) % 6 {
            0 | 1 => s.do_send(step, rng),
            2 => s.do_receive(),
            3 => s.do_ack(),
            4 => s.do_nack(),
            _ => s.do_tick(step),
        }
        assert_conservation(&mut s.broker, s.src, s.dlq, &s.sent, &s.acked, s.now_s);
    }
    assert!(!s.sent.is_empty());
}

#[test]
fn property_deterministic_conservation_and_fifo_invariants() {
    run_conservation_workload(false);
    run_conservation_workload(true);
}

#[test]
fn queue_payload_structs_deny_unknown_fields() {
    fn assert_strict<
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    >(
        item: &T,
        extra_key: &str,
    ) {
        let val = serde_json::to_value(item).expect("serialize");
        assert_eq!(
            serde_json::from_value::<T>(val.clone()).expect("roundtrip"),
            *item
        );
        let mut bad = val;
        bad[extra_key] = serde_json::json!(true);
        assert!(serde_json::from_value::<T>(bad)
            .unwrap_err()
            .to_string()
            .contains(extra_key));
    }

    let meta = DeadLetterMetadata {
        source_queue: "jobs".into(),
        original_message_id: "m1".into(),
        delivery_count: 3,
        moved_at_s: 9,
    };
    assert_strict(&QueueConfig::fifo("q"), "extra_config");
    assert_strict(&SendRequest::new("b").with_group("g"), "extra_request");
    assert_strict(
        &SendOutcome {
            message_id: "m1".into(),
            deduplicated: false,
        },
        "extra_send",
    );
    assert_strict(&meta, "extra_dlq_meta");
    assert_strict(
        &ReceivedMessage {
            message_id: "m1".into(),
            receipt_handle: "r".into(),
            body: "b".into(),
            group_id: None,
            receive_count: 1,
            enqueued_at_s: 1,
            visible_at_s: 2,
            dead_letter: Some(meta),
        },
        "extra_received",
    );
    assert_strict(
        &ReplayOutcome {
            replayed: 1,
            remaining_in_dlq: 0,
        },
        "extra_replay",
    );
    assert_strict(
        &QueueStats {
            ready: 1,
            in_flight: 0,
            total: 1,
        },
        "extra_stats",
    );
    assert_strict(
        &QueueSnapshot {
            ready_ids: vec!["m1".into()],
            in_flight_ids: vec![],
        },
        "extra_snapshot",
    );
}
