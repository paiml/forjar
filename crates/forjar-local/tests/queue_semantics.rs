//! Deterministic examples for the W16a queue core.

use forjar_local::{LocalQueue, QueueConfig, QueueError};

fn queue(timeout: u64) -> LocalQueue {
    LocalQueue::new(QueueConfig {
        visibility_timeout_ms: timeout,
    })
}

#[test]
fn send_receive_delete_roundtrip_in_send_order() {
    let mut q = queue(10);
    let a = q.send("a", 0);
    let b = q.send("b", 0);
    let got = q.receive(0, 10);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].receipt.message_id(), a);
    assert_eq!(got[1].receipt.message_id(), b);
    assert_eq!(got[0].body, "a");
    assert_eq!(got[0].receive_count, 1);
    for d in got {
        q.delete(d.receipt).unwrap();
    }
    assert!(q.is_empty());
}

#[test]
fn visibility_timeout_hides_then_redelivers() {
    let mut q = queue(10);
    q.send("x", 0);
    assert_eq!(q.receive(0, 1).len(), 1);
    assert!(q.receive(9, 1).is_empty());
    let again = q.receive(10, 1);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].receive_count, 2);
}

#[test]
fn stale_receipt_is_rejected_after_redelivery() {
    let mut q = queue(10);
    q.send("x", 0);
    let first = q.receive(0, 1).remove(0).receipt;
    let second = q.receive(10, 1).remove(0).receipt;
    assert_eq!(q.delete(first), Err(QueueError::InvalidReceipt));
    q.delete(second).unwrap();
    assert_eq!(q.delete(second), Err(QueueError::InvalidReceipt));
}

#[test]
fn change_visibility_zero_makes_message_visible_now() {
    let mut q = queue(1000);
    q.send("x", 0);
    let r = q.receive(0, 1).remove(0).receipt;
    assert!(q.receive(1, 1).is_empty());
    q.change_visibility(r, 0, 1).unwrap();
    assert_eq!(q.receive(1, 1).len(), 1);
}
