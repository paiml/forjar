//! `sqs_queue` spec validation (W04a).

use super::*;
use crate::core::types::{ResourceType, SqsSpec};

fn res() -> Resource {
    let sqs = SqsSpec {
        queue: Some("gh-agents".into()),
        region: Some("us-east-1".into()),
        ..Default::default()
    };
    Resource {
        resource_type: ResourceType::SqsQueue,
        sqs,
        ..Default::default()
    }
}

#[test]
fn a_minimal_declaration_is_accepted_with_defaults() {
    let s = spec_of(&res()).unwrap();
    assert!(!s.fifo && !s.absent && s.dlq.is_none());
    assert_eq!((s.visibility_timeout_s, s.retention_s), (30, 345_600));
}

#[test]
fn a_fifo_queue_needs_the_suffix_and_a_fifo_dlq() {
    let mut r = res();
    r.sqs.fifo = Some(true);
    assert!(spec_of(&r).is_err(), "fifo without .fifo suffix");
    r.sqs.queue = Some("gh-agents.fifo".into());
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    assert!(spec_of(&r).is_err(), "fifo with a standard dlq");
    r.sqs.dlq = Some("gh-dlq.fifo".into());
    assert!(spec_of(&r).is_ok());
    r.sqs.fifo = None;
    assert!(spec_of(&r).is_err(), "standard queue must not end in .fifo");
}

/// One declaration mutation: edits a valid resource into a refused one.
type Mutation = fn(&mut Resource);

#[test]
fn bad_declarations_are_refused() {
    let cases: Vec<(&str, Mutation)> = vec![
        ("no region", |r| r.sqs.region = None),
        ("name too long", |r| r.sqs.queue = Some("a".repeat(81))),
        ("name with a quote", |r| r.sqs.queue = Some("a'b".into())),
        ("visibility over 12h", |r| {
            r.sqs.visibility_timeout_s = Some(43_201)
        }),
        ("retention under 60s", |r| r.sqs.retention_s = Some(59)),
        ("receive wait over 20s", |r| r.sqs.receive_wait_s = Some(21)),
        ("dlq without max", |r| r.sqs.dlq = Some("x-dlq".into())),
        ("dlq is the queue", |r| {
            r.sqs.dlq = Some("gh-agents".into());
            r.sqs.max_receive = Some(5);
        }),
        ("sse off", |r| r.sqs.sse = Some(false)),
        ("tag value with newline", |r| {
            r.sqs.tags.insert("k".into(), "a\nb".into());
        }),
        ("unknown state", |r| r.state = Some("paused".into())),
    ];
    for (label, break_it) in cases {
        let mut r = res();
        break_it(&mut r);
        assert!(spec_of(&r).is_err(), "{label} must be refused");
    }
}
