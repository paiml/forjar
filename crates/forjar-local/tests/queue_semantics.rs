//! Deterministic examples for the queue core. Property tests live in queue_properties.rs.

use forjar_local::{LocalQueue, QueueConfig, QueueError};

fn cfg(timeout: u64, max: u32) -> QueueConfig {
    QueueConfig {
        visibility_timeout_ms: timeout,
        max_receive_count: max,
    }
}

#[test]
fn zero_max_receive_count_is_rejected() {
    assert_eq!(
        LocalQueue::new(cfg(10, 0)).unwrap_err(),
        QueueError::InvalidConfig
    );
}

#[test]
fn send_receive_delete_roundtrip_in_send_order() {
    let mut q = LocalQueue::new(cfg(10, 3)).unwrap();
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
    let mut q = LocalQueue::new(cfg(10, 5)).unwrap();
    q.send("x", 0);
    assert_eq!(q.receive(0, 1).len(), 1);
    assert!(q.receive(9, 1).is_empty());
    let again = q.receive(10, 1);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].receive_count, 2);
}

#[test]
fn stale_receipt_is_rejected_after_redelivery() {
    let mut q = LocalQueue::new(cfg(10, 5)).unwrap();
    q.send("x", 0);
    let first = q.receive(0, 1).remove(0).receipt;
    let second = q.receive(10, 1).remove(0).receipt;
    assert_eq!(q.delete(first), Err(QueueError::InvalidReceipt));
    q.delete(second).unwrap();
    assert_eq!(q.delete(second), Err(QueueError::InvalidReceipt));
}

#[test]
fn change_visibility_zero_makes_message_visible_now() {
    let mut q = LocalQueue::new(cfg(1000, 5)).unwrap();
    q.send("x", 0);
    let r = q.receive(0, 1).remove(0).receipt;
    assert!(q.receive(1, 1).is_empty());
    q.change_visibility(r, 0, 1).unwrap();
    assert_eq!(q.receive(1, 1).len(), 1);
}

#[test]
fn message_moves_to_dead_letters_on_receive_after_max_receives() {
    let mut q = LocalQueue::new(cfg(10, 2)).unwrap();
    q.send("x", 0);
    assert_eq!(q.receive(0, 1).len(), 1);
    assert_eq!(q.receive(10, 1).len(), 1);
    assert!(q.receive(20, 1).is_empty());
    assert_eq!(q.dead_letter_count(), 1);
    assert!(q.is_empty());
    let dl = q.dead_letters().next().unwrap();
    assert_eq!(dl.body, "x");
    assert_eq!(dl.receive_count, 2);
}

#[test]
fn redrive_replays_dead_letters_and_resets_attempts() {
    let mut q = LocalQueue::new(cfg(10, 1)).unwrap();
    q.send("x", 0);
    q.receive(0, 1);
    assert!(q.receive(10, 1).is_empty());
    assert_eq!(q.redrive(20), 1);
    assert_eq!(q.dead_letter_count(), 0);
    let replay = q.receive(20, 1);
    assert_eq!(replay.len(), 1);
    assert_eq!(replay[0].receive_count, 2);
    assert_eq!(replay[0].body, "x");
}
