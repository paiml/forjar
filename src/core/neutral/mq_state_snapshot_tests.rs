use super::*;
use crate::core::neutral::mq_state_types::{MqEvent, MqPriority, QuorumReceipt};

fn valid_entry(pr: u64, sha: &str, seq: u64) -> MqEntry {
    MqEntry {
        pr_number: pr,
        head_sha: sha.into(),
        priority: MqPriority::Normal,
        enqueued_seq: seq,
        pmat_ticket: Some("PMAT-1579".into()),
        receipt: Some(QuorumReceipt {
            reviewed_sha: sha.into(),
            lane_models: vec!["haiku".into(), "sonnet".into(), "opus".into()],
            author_model: "gemini-4-neon-high".into(),
            waived: false,
        }),
    }
}

fn valid_raw() -> RawMergeQueueState {
    RawMergeQueueState {
        repo: "paiml/forjar".into(),
        base_sha: "base0".into(),
        hotfix_actors: vec!["Arbiter-Cop".into(), "arbiter-cop".into(), " ".into()],
        hotfix_denials: vec![(1, "Rogue".into()), (1, "rogue".into()), (2, "   ".into())],
        batch_epoch: 3,
        entries: BTreeMap::from([(1, valid_entry(1, "s1", 1))]),
        current_head: BTreeMap::from([(1, "s1".into()), (2, "s2".into())]),
        seen_heads: BTreeMap::from([
            (1, vec!["s1-old".into(), "s1".into(), "s1".into()]),
            (2, vec!["s2".into()]),
            (9, vec!["s9-closed".into()]),
        ]),
        reconcile_required: BTreeSet::from([2]),
        closed_prs: vec![9, 9],
        next_seq: 2,
    }
}

#[test]
fn live_state_serde_roundtrip_and_normalization_succeed() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).expect("mq");
    mq.apply_event(MqEvent::Enqueue {
        entry: valid_entry(10, "sha-10", 0),
        requested_hotfix_by: Some("arbiter-cop".into()),
    })
    .expect("e10");
    mq.apply_event(MqEvent::Enqueue {
        entry: valid_entry(11, "sha-11", 0),
        requested_hotfix_by: Some("rogue".into()),
    })
    .expect("e11");
    mq.apply_event(MqEvent::Enqueue {
        entry: valid_entry(12, "sha-12", 0),
        requested_hotfix_by: None,
    })
    .expect("e12");
    assert_eq!(
        mq.apply_event(MqEvent::Synchronize {
            pr_number: 12,
            before_sha: Some("wrong".into()),
            new_head_sha: "sha-12-v2".into(),
        }),
        Err(MqEntryError::ReconcileRequired(12))
    );
    mq.apply_event(MqEvent::Enqueue {
        entry: valid_entry(13, "sha-13", 0),
        requested_hotfix_by: None,
    })
    .expect("e13");
    mq.apply_event(MqEvent::PrClosed { pr_number: 13 })
        .expect("close-13");

    let json = serde_json::to_string(&mq).expect("serialize");
    let back: MergeQueueState = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, mq);

    // Unknown field in JSON fails closed via deny_unknown_fields
    let mut val: serde_json::Value = serde_json::from_str(&json).expect("json-val");
    val["bogus_field"] = serde_json::json!(true);
    let err = serde_json::from_value::<MergeQueueState>(val).unwrap_err();
    assert!(err.to_string().contains("bogus_field"));

    // Raw normalization: dedupes actors, denials (blank -> <blank>), closed_prs, and seen_heads
    let norm = MergeQueueState::try_from(valid_raw()).expect("valid-raw");
    assert_eq!(norm.hotfix_actors().len(), 1);
    assert_eq!(
        norm.hotfix_denials(),
        &[(1, "rogue".to_owned()), (2, "<blank>".to_owned())]
    );
    assert_eq!(norm.closed_prs, vec![9]);
    assert_eq!(
        norm.seen_heads[&1],
        vec!["s1-old".to_owned(), "s1".to_owned()]
    );
}

#[test]
fn rejects_every_scalar_and_capacity_snapshot_defect() {
    let mut blank_repo = valid_raw();
    blank_repo.repo = "  ".into();
    assert_eq!(
        MergeQueueState::try_from(blank_repo),
        Err(MqSnapshotError::BlankRepo)
    );

    let mut blank_base = valid_raw();
    blank_base.base_sha = "".into();
    assert_eq!(
        MergeQueueState::try_from(blank_base),
        Err(MqSnapshotError::BlankBaseSha)
    );

    for bad_seq in [0, u64::MAX] {
        let mut r = valid_raw();
        r.next_seq = bad_seq;
        assert_eq!(
            MergeQueueState::try_from(r),
            Err(MqSnapshotError::InvalidNextSeq(bad_seq))
        );
    }

    let mut bad_ep = valid_raw();
    bad_ep.batch_epoch = u64::MAX;
    assert_eq!(
        MergeQueueState::try_from(bad_ep),
        Err(MqSnapshotError::InvalidBatchEpoch(u64::MAX))
    );

    let mut too_many_actors = valid_raw();
    too_many_actors.hotfix_actors = vec!["a".into(); MAX_HOTFIX_ACTORS + 1];
    assert_eq!(
        MergeQueueState::try_from(too_many_actors),
        Err(MqSnapshotError::HotfixActorsExceeded {
            count: MAX_HOTFIX_ACTORS + 1,
            max: MAX_HOTFIX_ACTORS,
        })
    );

    let mut too_many_denials = valid_raw();
    too_many_denials.hotfix_denials = vec![(1, "x".into()); MAX_HOTFIX_DENIALS + 1];
    assert_eq!(
        MergeQueueState::try_from(too_many_denials),
        Err(MqSnapshotError::HotfixDenialsExceeded {
            count: MAX_HOTFIX_DENIALS + 1,
            max: MAX_HOTFIX_DENIALS,
        })
    );

    let mut too_many_closed = valid_raw();
    too_many_closed.closed_prs = (1000..=(1000 + MAX_CLOSED_TOMBSTONES as u64)).collect();
    assert_eq!(
        MergeQueueState::try_from(too_many_closed),
        Err(MqSnapshotError::ClosedTombstonesExceeded {
            count: MAX_CLOSED_TOMBSTONES + 1,
            max: MAX_CLOSED_TOMBSTONES,
        })
    );

    let mut too_many_seen = valid_raw();
    too_many_seen.seen_heads.insert(
        1,
        (0..=MAX_SEEN_HEADS_PER_PR)
            .map(|i| format!("sha-{i}"))
            .collect(),
    );
    assert_eq!(
        MergeQueueState::try_from(too_many_seen),
        Err(MqSnapshotError::SeenHeadsExceeded {
            pr: 1,
            count: MAX_SEEN_HEADS_PER_PR + 1,
            max: MAX_SEEN_HEADS_PER_PR,
        })
    );

    let mut too_many_tracked = valid_raw();
    for pr in 100..(100 + MAX_TRACKED_PRS as u64) {
        too_many_tracked.reconcile_required.insert(pr);
    }
    assert!(matches!(
        MergeQueueState::try_from(too_many_tracked),
        Err(MqSnapshotError::TrackedPrsExceeded { max, .. }) if max == MAX_TRACKED_PRS
    ));
}

#[test]
fn rejects_every_cross_field_entry_and_head_invariant_violation() {
    // Closed PR still active in entries / current_head / reconcile_required
    let mut closed_active = valid_raw();
    closed_active.closed_prs.push(1);
    assert_eq!(
        MergeQueueState::try_from(closed_active),
        Err(MqSnapshotError::ClosedPrStillActive(1))
    );

    // Reconcile-required PR still queued in entries
    let mut rec_queued = valid_raw();
    rec_queued.reconcile_required.insert(1);
    assert_eq!(
        MergeQueueState::try_from(rec_queued),
        Err(MqSnapshotError::ReconcileRequiredPrQueued(1))
    );

    // Orphan seen_heads (neither active nor closed)
    let mut orphan = valid_raw();
    orphan.seen_heads.insert(77, vec!["s77".into()]);
    assert_eq!(
        MergeQueueState::try_from(orphan),
        Err(MqSnapshotError::OrphanSeenHeads(77))
    );

    // Blank SHA in seen_heads, blank SHA in current_head, current_head absent from seen_heads
    let mut blank_seen = valid_raw();
    blank_seen
        .seen_heads
        .get_mut(&1)
        .expect("1")
        .push("  ".into());
    assert!(matches!(
        MergeQueueState::try_from(blank_seen),
        Err(MqSnapshotError::InvalidHeadSha { pr: 1, .. })
    ));
    let mut blank_cur = valid_raw();
    blank_cur.current_head.insert(2, " ".into());
    assert!(matches!(
        MergeQueueState::try_from(blank_cur),
        Err(MqSnapshotError::InvalidHeadSha { pr: 2, .. })
    ));
    let mut unrecorded_cur = valid_raw();
    unrecorded_cur
        .current_head
        .insert(2, "s2-unrecorded".into());
    assert!(matches!(
        MergeQueueState::try_from(unrecorded_cur),
        Err(MqSnapshotError::InvalidHeadSha { pr: 2, .. })
    ));

    // Entry map key mismatch, failed entry gate, out-of-range seq, duplicate seq, head mismatch
    let mut key_mismatch = valid_raw();
    key_mismatch.entries.insert(1, valid_entry(99, "s1", 1));
    assert_eq!(
        MergeQueueState::try_from(key_mismatch),
        Err(MqSnapshotError::PrKeyMismatch {
            key: 1,
            entry_pr: 99
        })
    );

    let mut bad_gate = valid_raw();
    bad_gate.entries.get_mut(&1).expect("1").receipt = None;
    assert_eq!(
        MergeQueueState::try_from(bad_gate),
        Err(MqSnapshotError::InvalidEntry(MqEntryError::MissingReceipt(
            1
        )))
    );

    for bad_seq in [0, 2] {
        let mut r = valid_raw();
        r.entries.get_mut(&1).expect("1").enqueued_seq = bad_seq;
        assert_eq!(
            MergeQueueState::try_from(r),
            Err(MqSnapshotError::InvalidEnqueuedSeq {
                pr: 1,
                seq: bad_seq,
                next_seq: 2,
            })
        );
    }

    let mut dup_seq = valid_raw();
    dup_seq.next_seq = 5;
    dup_seq.reconcile_required.remove(&2);
    dup_seq.entries.insert(2, valid_entry(2, "s2", 1));
    assert_eq!(
        MergeQueueState::try_from(dup_seq),
        Err(MqSnapshotError::DuplicateEnqueuedSeq { pr: 2, seq: 1 })
    );

    let mut head_mismatch = valid_raw();
    head_mismatch.entries.get_mut(&1).expect("1").head_sha = "s1-old".into();
    head_mismatch
        .entries
        .get_mut(&1)
        .expect("1")
        .receipt
        .as_mut()
        .expect("r")
        .reviewed_sha = "s1-old".into();
    assert_eq!(
        MergeQueueState::try_from(head_mismatch),
        Err(MqSnapshotError::EntryHeadMismatch {
            pr: 1,
            entry_head: "s1-old".into(),
            current_head: Some("s1".into()),
        })
    );

    // Every MqSnapshotError variant formats a non-empty Display string
    let all_errs = [
        MqSnapshotError::BlankRepo,
        MqSnapshotError::BlankBaseSha,
        MqSnapshotError::InvalidNextSeq(0),
        MqSnapshotError::InvalidBatchEpoch(u64::MAX),
        MqSnapshotError::HotfixActorsExceeded { count: 65, max: 64 },
        MqSnapshotError::HotfixDenialsExceeded {
            count: 257,
            max: 256,
        },
        MqSnapshotError::ClosedTombstonesExceeded {
            count: 1025,
            max: 1024,
        },
        MqSnapshotError::SeenHeadsExceeded {
            pr: 1,
            count: 65,
            max: 64,
        },
        MqSnapshotError::TrackedPrsExceeded {
            count: 1025,
            max: 1024,
        },
        MqSnapshotError::ClosedPrStillActive(1),
        MqSnapshotError::ReconcileRequiredPrQueued(1),
        MqSnapshotError::OrphanSeenHeads(1),
        MqSnapshotError::PrKeyMismatch {
            key: 1,
            entry_pr: 2,
        },
        MqSnapshotError::InvalidEntry(MqEntryError::MissingReceipt(1)),
        MqSnapshotError::InvalidEnqueuedSeq {
            pr: 1,
            seq: 0,
            next_seq: 2,
        },
        MqSnapshotError::DuplicateEnqueuedSeq { pr: 2, seq: 1 },
        MqSnapshotError::EntryHeadMismatch {
            pr: 1,
            entry_head: "a".into(),
            current_head: Some("b".into()),
        },
        MqSnapshotError::InvalidHeadSha {
            pr: 1,
            detail: "blank".into(),
        },
    ];
    for err in all_errs {
        assert!(!err.to_string().is_empty());
    }
}
