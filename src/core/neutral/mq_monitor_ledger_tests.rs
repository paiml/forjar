use super::*;

fn enq(pr: u64, hotfix: bool, seq: u64, at: u64) -> MqSpanEvent {
    MqSpanEvent::PrEnqueued {
        repo: "r".into(),
        pr_number: pr,
        priority_hotfix: hotfix,
        enqueued_seq: seq,
        at_unix_ms: at,
    }
}

fn mrg(pr: u64, hotfix: bool, seq: u64, at: u64) -> MqSpanEvent {
    MqSpanEvent::PrMerged {
        repo: "r".into(),
        pr_number: pr,
        priority_hotfix: hotfix,
        enqueued_seq: seq,
        at_unix_ms: at,
    }
}

fn ejt(pr: u64, reason: &str, at: u64) -> MqSpanEvent {
    MqSpanEvent::PrEjected {
        repo: "r".into(),
        pr_number: pr,
        reason: reason.into(),
        at_unix_ms: at,
    }
}

fn snap(queued: &[u64], at: u64) -> MqSpanEvent {
    MqSpanEvent::QueueSnapshot {
        repo: "r".into(),
        queued_prs: queued.to_vec(),
        at_unix_ms: at,
    }
}

/// Feed `setup` cleanly, then return the violation raised by `last`.
fn trips(setup: &[MqSpanEvent], last: MqSpanEvent) -> MqViolation {
    let mut ledger = QueueLedger::default();
    for ev in setup {
        assert_eq!(ledger.observe(ev), None, "setup tripped on {ev:?}");
    }
    ledger
        .observe(&last)
        .unwrap_or_else(|| panic!("passed: {last:?}"))
}

#[test]
fn c17_lost_pr_is_caught_by_snapshot_reconciliation() {
    let v = trips(
        &[enq(1, false, 1, 10), enq(2, false, 2, 10)],
        snap(&[2], 20),
    );
    assert_eq!(v.contract_id, "C-17");
    assert!(v.detail.contains("PRs [1] lost"), "{v}");
}

#[test]
fn c17_snapshot_listing_terminal_or_duplicate_prs_trips() {
    let merged = [enq(1, false, 1, 10), mrg(1, false, 1, 11)];
    assert!(trips(&merged, snap(&[1], 20))
        .detail
        .contains("merged or ejected yet still queued"));
    let ejected = [enq(1, false, 1, 10), ejt(1, "culprit", 11)];
    assert!(trips(&ejected, snap(&[1], 20))
        .detail
        .contains("still queued"));
    let queued = [enq(1, false, 1, 10)];
    assert!(trips(&queued, snap(&[1, 1], 20))
        .detail
        .contains("lists a PR twice"));
}

#[test]
fn snapshot_ignores_transitions_after_its_own_time() {
    let mut ledger = QueueLedger::default();
    // Enqueued after the snapshot was taken: absent from it is not lost.
    // Merged after the snapshot was taken: listed in it is not a double merge.
    for ev in [
        enq(1, false, 1, 10),
        enq(2, false, 2, 10),
        mrg(1, false, 1, 30),
        enq(3, true, 1, 40),
        snap(&[1, 2], 20),
        ejt(2, "head moved", 50),
        enq(2, false, 3, 60),
        snap(&[2, 3], 70),
    ] {
        assert_eq!(ledger.observe(&ev), None, "{ev:?}");
    }
    assert_eq!(ledger.last_snapshot_at("r"), Some(70));
    assert_eq!(ledger.last_snapshot_at("other"), None);
}

#[test]
fn c17_merge_and_eject_need_queue_evidence_and_happen_once() {
    let q = || enq(1, false, 1, 10);
    let cases = [
        (
            vec![q(), mrg(1, false, 1, 11)],
            mrg(1, false, 1, 12),
            "merged more than once",
        ),
        (vec![], mrg(1, false, 1, 11), "no enqueue span"),
        (
            vec![q(), ejt(1, "culprit", 11)],
            mrg(1, false, 1, 12),
            "after ejection",
        ),
        (
            vec![q(), mrg(1, false, 1, 11)],
            enq(1, false, 2, 12),
            "enqueued again after it merged",
        ),
        (vec![q()], ejt(1, "  ", 11), "without a reason"),
        (
            vec![],
            ejt(1, "culprit", 11),
            "ejected with no enqueue span",
        ),
        (
            vec![q(), mrg(1, false, 1, 11)],
            ejt(1, "late", 12),
            "ejected after it merged",
        ),
    ];
    for (setup, last, want) in cases {
        let v = trips(&setup, last);
        assert_eq!(v.contract_id, "C-17", "{v}");
        assert!(v.detail.contains(want), "{v} lacks {want}");
    }
}

#[test]
fn ejected_pr_may_requeue_and_merge_and_duplicate_eject_is_idempotent() {
    let mut ledger = QueueLedger::default();
    for ev in [
        enq(1, false, 1, 10),
        ejt(1, "culprit", 11),
        ejt(1, "culprit", 11),
        enq(1, false, 2, 12),
        mrg(1, false, 2, 13),
        snap(&[], 14),
    ] {
        assert_eq!(ledger.observe(&ev), None, "{ev:?}");
    }
    // A merged PR stays merged: a late eject cannot reopen it.
    assert!(ledger.observe(&ejt(1, "late", 15)).is_some());
    assert!(ledger.observe(&mrg(1, false, 2, 16)).is_some());
}

#[test]
fn c15_fifo_per_lane_and_merge_must_match_enqueue() {
    let lanes = [enq(1, true, 5, 1), enq(2, true, 5, 2), mrg(1, true, 5, 3)];
    let v = trips(&lanes, mrg(2, true, 5, 4));
    assert_eq!(v.contract_id, "C-15");
    assert!(v.detail.contains("out of FIFO order"), "{v}");
    for last in [mrg(1, false, 2, 2), mrg(1, true, 1, 2)] {
        let v = trips(&[enq(1, false, 1, 1)], last);
        assert_eq!(v.contract_id, "C-15");
        assert!(v.detail.contains("!= enqueue"), "{v}");
    }
    // Lanes are independent; seq 0 is a valid first merge in each.
    let mut ledger = QueueLedger::default();
    for ev in [
        enq(1, false, 0, 1),
        enq(2, true, 0, 1),
        mrg(2, true, 0, 2),
        mrg(1, false, 0, 3),
    ] {
        assert_eq!(ledger.observe(&ev), None, "{ev:?}");
    }
    // A rejected out-of-order merge does not lower the lane high-water mark.
    let mut ledger = QueueLedger::default();
    for ev in [
        enq(1, false, 9, 1),
        enq(2, false, 3, 1),
        enq(3, false, 5, 1),
        mrg(1, false, 9, 2),
    ] {
        assert_eq!(ledger.observe(&ev), None);
    }
    assert!(ledger.observe(&mrg(2, false, 3, 3)).is_some());
    assert!(ledger.observe(&mrg(3, false, 5, 4)).is_some());
}

#[test]
fn non_queue_events_are_not_the_ledgers_business() {
    let mut ledger = QueueLedger::default();
    let ev = MqSpanEvent::CollectorDown {
        repo: "r".into(),
        detail: "x".into(),
    };
    assert_eq!(ledger.observe(&ev), None);
    assert_eq!(ledger.last_snapshot_at("r"), None);
}
