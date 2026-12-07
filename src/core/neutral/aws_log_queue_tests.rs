use super::*;
use crate::core::neutral::contract::assert_rejects_unsupported_capability;
use serde_json::json;

fn mk(id: &str, y: &str) -> Res {
    Res {
        id: id.into(),
        spec: serde_yaml_ng::from_str(y).expect(id),
    }
}

fn verify_lifecycle(p: &AwsLogQueueProvider, v1: &Res, v2: &Res, drift: impl FnOnce()) {
    assert_eq!(p.plan(v1).expect("p1").action, A::Create);
    let a1 = p.apply(v1).expect("a1");
    assert_eq!((a1.action, a1.writes), (A::Create, 1));
    assert_eq!(
        p.observe(&v1.id).expect("o1").expect("s1").state_hash,
        a1.state_hash
    );
    assert_eq!(p.plan(v1).expect("np").action, A::NoOp);
    assert_eq!(p.apply(v1).expect("na").writes, 0);
    let a2 = p.apply(v2).expect("a2");
    assert_eq!((a2.action, a2.writes), (A::Update, 1));
    assert_ne!(a2.state_hash, a1.state_hash);
    assert_eq!(p.plan(v2).expect("cn").action, A::NoOp);
    drift();
    assert_eq!(p.plan(v2).expect("dp").action, A::Update);
    assert_eq!(p.apply(v2).expect("fx").state_hash, a2.state_hash);
    assert_eq!(
        p.observe(&v2.id).expect("o2").expect("s2").state_hash,
        a2.state_hash
    );
    assert_eq!(p.plan(v2).expect("pn").action, A::NoOp);
    assert_eq!(p.destroy(&v2.id).expect("rm"), DestroyOutcome(true));
    assert!(p.observe(&v2.id).expect("ab").is_none());
    assert!(matches!(p.destroy(&v2.id), Err(E::NotFound(_))));
}

#[test]
fn log_group_full_lifecycle_and_rendered_json() {
    let p = AwsLogQueueProvider::fake();
    assert_eq!(p.name(), "aws");
    let v1 = mk("lg", "type: log_sink\nlog_name: a\nlog_retention_days: 30");
    let v2 = mk("lg", "type: log_sink\nlog_name: a\nlog_retention_days: 400");
    let r1 = p.render(&v1).expect("r1");
    assert_eq!(r1.len(), 1);
    assert_eq!(r1[0].kind, "log_group");
    assert_eq!(r1[0].id, "lg");
    assert_eq!(
        r1[0].body,
        json!({
            "log_group_name": "a",
            "retention_in_days": 30,
            "encryption": "aws:kms",
            "tags": { "managed_by": "forjar" },
        })
    );
    verify_lifecycle(&p, &v1, &v2, || {
        assert_eq!(p.logs.writes.get(), 2);
        let obs = p.observe("lg").expect("obs").expect("some");
        assert_eq!(obs.attributes[0]["body"]["retention_in_days"], json!(400));
        p.logs.inject_drift("lg", Default::default()).expect("dr");
    });
}

#[test]
fn sqs_standard_and_fifo_dlq_lifecycle_and_rendered_json() {
    let p = AwsLogQueueProvider::fake();
    let s1 = mk("s", "type: queue\nqueue_name: j\nqueue_ack_timeout_s: 60");
    let s2 = mk("s", "type: queue\nqueue_name: j\nqueue_ack_timeout_s: 120");
    let rs = p.render(&s1).expect("rs");
    assert_eq!(rs.len(), 1);
    assert_eq!(rs[0].kind, "sqs_queue");
    assert_eq!(rs[0].id, "s");
    assert_eq!(
        rs[0].body,
        json!({
            "queue_name": "j",
            "fifo_queue": false,
            "visibility_timeout_s": 60,
            "retention_s": 345_600,
            "receive_wait_time_s": 20,
            "sse_enabled": true,
            "is_dead_letter": false,
        })
    );
    verify_lifecycle(&p, &s1, &s2, || {
        p.sqs.inject_drift("s", Default::default()).expect("sd");
    });

    let f1 = mk(
        "ag",
        "type: queue\nqueue_name: ag\nqueue_ordered: true\nqueue_dedup: message_id\nqueue_ack_timeout_s: 180\nqueue_dead_letter: ag-dlq\nqueue_max_deliveries: 5",
    );
    let f2 = mk(
        "ag",
        "type: queue\nqueue_name: ag.fifo\nqueue_ordered: true\nqueue_ack_timeout_s: 240\nqueue_dead_letter: ag-dlq.fifo\nqueue_max_deliveries: 8",
    );
    let r1 = p.render(&f1).expect("rf");
    assert_eq!(r1.len(), 1);
    assert_eq!(r1[0].kind, "sqs_queue");
    assert_eq!(r1[0].id, "ag");
    assert_eq!(
        r1[0].body,
        json!({
            "queue_name": "ag.fifo",
            "fifo_queue": true,
            "visibility_timeout_s": 180,
            "retention_s": 345_600,
            "receive_wait_time_s": 20,
            "sse_enabled": true,
            "deduplication": "message_id",
            "redrive_policy": {
                "dead_letter_target": "ag-dlq.fifo",
                "max_receive_count": 5,
            },
            "is_dead_letter": false,
        })
    );
    let h1 = canonical_hash(&r1).expect("h1");
    assert_eq!(h1, canonical_hash(&p.render(&f1).expect("r2")).expect("h2"));
    verify_lifecycle(&p, &f1, &f2, || {
        p.sqs.inject_drift("ag", Default::default()).expect("fd");
    });
}

#[test]
fn id_reuse_across_kinds_rejected_and_destroy_cleans_both() {
    let p = AwsLogQueueProvider::fake();
    let lg = mk(
        "shared",
        "type: log_sink\nlog_name: app-logs\nlog_retention_days: 14",
    );
    let sq = mk("shared", "type: queue\nqueue_name: app-q");
    p.apply(&lg).expect("apply log_sink");
    let err = p.apply(&sq).expect_err("queue on log_sink id must fail");
    assert!(matches!(err, E::InvalidResource(ref m) if m.contains("log_group")));
    assert!(p.logs.describe_log_group("shared").expect("d1").is_some());
    assert!(p.sqs.describe_queue("shared").expect("d2").is_none());

    let sq2 = mk("shared-q", "type: queue\nqueue_name: q2");
    let lg2 = mk(
        "shared-q",
        "type: log_sink\nlog_name: l2\nlog_retention_days: 7",
    );
    p.apply(&sq2).expect("apply queue");
    let err2 = p.apply(&lg2).expect_err("log_sink on queue id must fail");
    assert!(matches!(err2, E::InvalidResource(ref m) if m.contains("sqs_queue")));
    assert!(p.sqs.describe_queue("shared-q").expect("d3").is_some());
    assert!(p.logs.describe_log_group("shared-q").expect("d4").is_none());

    // Simulate pre-existing duplicate entries in both stores; destroy must clean both.
    p.logs
        .put_log_group("dup", &AwsLogGroup::default())
        .expect("put log");
    p.sqs
        .put_queue("dup", &AwsSqsQueue::default())
        .expect("put sqs");
    assert_eq!(p.destroy("dup").expect("destroy dup"), DestroyOutcome(true));
    assert!(p.logs.describe_log_group("dup").expect("c1").is_none());
    assert!(p.sqs.describe_queue("dup").expect("c2").is_none());

    // Destroy error path must NOT short-circuit: even when logs delete fails, sqs delete runs.
    p.logs
        .put_log_group("err-dup", &AwsLogGroup::default())
        .expect("put log err");
    p.sqs
        .put_queue("err-dup", &AwsSqsQueue::default())
        .expect("put sqs err");
    p.logs.fail_deletes.set(true);
    assert!(matches!(p.destroy("err-dup"), Err(E::Backend(_))));
    assert!(p.sqs.describe_queue("err-dup").expect("c3").is_none());
    p.logs.fail_deletes.set(false);
    assert_eq!(p.destroy("err-dup").expect("c4"), DestroyOutcome(true));

    // SQS-side delete error must also propagate after logs delete runs.
    p.logs
        .put_log_group("err-sqs", &AwsLogGroup::default())
        .expect("put log err2");
    p.sqs
        .put_queue("err-sqs", &AwsSqsQueue::default())
        .expect("put sqs err2");
    p.sqs.fail_deletes.set(true);
    assert!(matches!(p.destroy("err-sqs"), Err(E::Backend(_))));
    assert!(p.logs.describe_log_group("err-sqs").expect("c5").is_none());
    p.sqs.fail_deletes.set(false);
    assert_eq!(p.destroy("err-sqs").expect("c6"), DestroyOutcome(true));
}

#[test]
fn refusals_and_read_errors() {
    let p = AwsLogQueueProvider::fake();
    let fn_r = mk("rx", "type: function");
    assert_rejects_unsupported_capability(&p, &fn_r, C::Function).expect("fn");
    let log_bad = [
        ("", "type: log_sink\nlog_name: a\nlog_retention_days: 30"),
        ("l1", "type: log_sink\nlog_name: ''\nlog_retention_days: 30"),
        ("l2", "type: log_sink\nlog_name: a"),
        ("l3", "type: log_sink\nlog_name: a\nlog_retention_days: 0"),
        ("l4", "type: log_sink\nlog_name: a\nlog_retention_days: 2"),
        ("l5", "type: log_sink\nlog_name: a\nlog_retention_days: 366"),
        (
            "l6",
            "type: log_sink\nlog_name: 'bad!log'\nlog_retention_days: 30",
        ),
        ("q1", "type: queue\nqueue_name: 'a b'"),
        ("q2", "type: queue\nqueue_name: s.fifo"),
        ("q3", "type: queue\nqueue_name: 'my!queue'"),
        (
            "q4",
            "type: queue\nqueue_name: '.fifo'\nqueue_ordered: true",
        ),
    ];
    for (id, y) in log_bad {
        assert!(matches!(p.plan(&mk(id, y)), Err(E::InvalidResource(_))));
    }
    assert!(p
        .render(&mk(
            "v0",
            "type: queue\nqueue_name: q0\nqueue_ack_timeout_s: 0"
        ))
        .is_ok());
    let q_bad = [
        "queue_ack_timeout_s: 43201",
        "queue_retention_s: 59",
        "queue_long_poll_s: 21",
        "queue_dead_letter: d",
        "queue_dead_letter: ''\nqueue_max_deliveries: 3",
        "queue_dead_letter: d.fifo\nqueue_max_deliveries: 3",
        "queue_dead_letter: d\nqueue_max_deliveries: 1001",
        "queue_max_deliveries: 3",
        "queue_is_dead_letter: true\nqueue_dead_letter: d",
        "queue_dedup: message_id",
        "queue_ordered: false\nqueue_dedup: content_hash",
    ];
    for extra in q_bad {
        let r = mk("q", &format!("type: queue\nqueue_name: q\n{extra}"));
        assert!(matches!(p.plan(&r), Err(E::InvalidResource(_))));
    }
    assert!(matches!(p.observe(""), Err(E::InvalidResource(_))));
    assert!(matches!(p.destroy("  "), Err(E::InvalidResource(_))));
    p.logs.fail_reads.set(true);
    assert!(matches!(p.observe("lg"), Err(E::Backend(_))));
    p.logs.fail_reads.set(false);
    p.sqs.fail_reads.set(true);
    assert!(matches!(p.observe("ag"), Err(E::Backend(_))));
    let (g, q) = (AwsLogGroup::default(), AwsSqsQueue::default());
    assert!(matches!(p.logs.inject_drift("x", g), Err(E::NotFound(_))));
    assert!(matches!(p.sqs.inject_drift("x", q), Err(E::NotFound(_))));
}
