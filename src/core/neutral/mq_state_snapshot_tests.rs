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
            (1, vec!["s1".into(), "s1-old".into(), "s1".into()]),
            (2, vec!["s2".into()]),
            (9, vec!["s9-closed".into()]),
        ]),
        reconcile_required: BTreeSet::from([2]),
        closed_prs: vec![9, 8, 9],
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

    // Cross-field semantic violations fail closed through live serde_json::from_str
    let mut bad_head: serde_json::Value = serde_json::from_str(&json).expect("json-val-2");
    bad_head["current_head"]["10"] = serde_json::json!("sha-10-drifted");
    bad_head["seen_heads"]["10"]
        .as_array_mut()
        .expect("seen-10")
        .push(serde_json::json!("sha-10-drifted"));
    let bad_head_json = serde_json::to_string(&bad_head).expect("ser-bad-head");
    let err_head = serde_json::from_str::<MergeQueueState>(&bad_head_json).unwrap_err();
    assert!(err_head
        .to_string()
        .contains("snapshot PR #10 entry head 'sha-10' != current_head Some(\"sha-10-drifted\")"));

    let mut bad_closed: serde_json::Value = serde_json::from_str(&json).expect("json-val-3");
    bad_closed["closed_prs"]
        .as_array_mut()
        .expect("closed")
        .push(serde_json::json!(10));
    let bad_closed_json = serde_json::to_string(&bad_closed).expect("ser-bad-closed");
    let err_closed = serde_json::from_str::<MergeQueueState>(&bad_closed_json).unwrap_err();
    assert!(err_closed
        .to_string()
        .contains("snapshot closed PR #10 also appears in active state"));

    // Duplicate JSON map key and duplicate reconcile_required set element fail closed
    let dup_key_json = json.replacen(
        "\"entries\":{\"10\":",
        "\"entries\":{\"10\":{\"pr_number\":999,\"head_sha\":\"\",\"priority\":\"normal\",\"enqueued_seq\":0,\"pmat_ticket\":null,\"receipt\":null},\"10\":",
        1,
    );
    assert_ne!(
        dup_key_json, json,
        "serialized json must contain entries[10]"
    );
    let err_dup_key = serde_json::from_str::<MergeQueueState>(&dup_key_json).unwrap_err();
    assert!(err_dup_key.to_string().contains("duplicate map key 10"));

    let dup_set_json = json.replacen(
        "\"reconcile_required\":[12]",
        "\"reconcile_required\":[12,12]",
        1,
    );
    assert_ne!(
        dup_set_json, json,
        "serialized json must contain reconcile_required[12]"
    );
    let err_dup_set = serde_json::from_str::<MergeQueueState>(&dup_set_json).unwrap_err();
    assert!(err_dup_set.to_string().contains("duplicate set element 12"));

    // Raw normalization: FIFO order on denials/closed_prs, LRU recency order on seen_heads
    let norm = MergeQueueState::try_from(valid_raw()).expect("valid-raw");
    assert_eq!(norm.hotfix_actors().len(), 1);
    assert_eq!(
        norm.hotfix_denials(),
        &[(1, "rogue".to_owned()), (2, "<blank>".to_owned())]
    );
    assert_eq!(norm.closed_prs, vec![9, 8]);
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

    // Exact-at-cap boundary snapshots must be accepted (kills any `>` -> `>=` mutation)
    let mut at_caps = valid_raw();
    at_caps.hotfix_actors = (0..MAX_HOTFIX_ACTORS)
        .map(|i| format!("actor-{i}"))
        .collect();
    at_caps.hotfix_denials = (0..MAX_HOTFIX_DENIALS)
        .map(|i| (i as u64 + 1, format!("rogue-{i}")))
        .collect();
    at_caps.closed_prs = (5000..(5000 + MAX_CLOSED_TOMBSTONES as u64)).collect();
    at_caps.seen_heads.remove(&9);
    let mut pr1_heads: Vec<String> = (1..MAX_SEEN_HEADS_PER_PR)
        .map(|i| format!("sha-cap-{i}"))
        .collect();
    pr1_heads.push("s1".into());
    at_caps.seen_heads.insert(1, pr1_heads);
    // valid_raw() already tracks PRs 1 and 2, so add MAX_TRACKED_PRS - 2 more active PRs
    for pr in 100..(100 + (MAX_TRACKED_PRS - 2) as u64) {
        at_caps.reconcile_required.insert(pr);
    }
    let loaded = MergeQueueState::try_from(at_caps).expect("exact-at-cap snapshot must succeed");
    assert_eq!(loaded.hotfix_actors().len(), MAX_HOTFIX_ACTORS);
    assert_eq!(loaded.hotfix_denials().len(), MAX_HOTFIX_DENIALS);
    assert_eq!(loaded.closed_prs.len(), MAX_CLOSED_TOMBSTONES);
    assert_eq!(loaded.seen_heads[&1].len(), MAX_SEEN_HEADS_PER_PR);
    assert_eq!(loaded.reconcile_required().len(), MAX_TRACKED_PRS - 1);
}

#[test]
fn rejects_every_cross_field_entry_and_head_invariant_violation() {
    // Closed PR still active in entries, or present ONLY in current_head (kills dropping current_head from active)
    let mut closed_active = valid_raw();
    closed_active.closed_prs.push(1);
    assert_eq!(
        MergeQueueState::try_from(closed_active),
        Err(MqSnapshotError::ClosedPrStillActive(1))
    );
    let mut closed_cur_only = valid_raw();
    closed_cur_only.current_head.insert(3, "s3".into());
    closed_cur_only.seen_heads.insert(3, vec!["s3".into()]);
    closed_cur_only.closed_prs.push(3);
    assert_eq!(
        MergeQueueState::try_from(closed_cur_only),
        Err(MqSnapshotError::ClosedPrStillActive(3))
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

    // Blank SHA in seen_heads, blank SHA in current_head, current_head absent from seen_heads (exact detail)
    let mut blank_seen = valid_raw();
    blank_seen
        .seen_heads
        .get_mut(&1)
        .expect("1")
        .push("  ".into());
    assert_eq!(
        MergeQueueState::try_from(blank_seen),
        Err(MqSnapshotError::InvalidHeadSha {
            pr: 1,
            detail: "blank SHA in seen_heads".into(),
        })
    );
    let mut blank_cur = valid_raw();
    blank_cur.current_head.insert(2, " ".into());
    assert_eq!(
        MergeQueueState::try_from(blank_cur),
        Err(MqSnapshotError::InvalidHeadSha {
            pr: 2,
            detail: "blank SHA in current_head".into(),
        })
    );
    let mut unrecorded_cur = valid_raw();
    unrecorded_cur
        .current_head
        .insert(2, "s2-unrecorded".into());
    assert_eq!(
        MergeQueueState::try_from(unrecorded_cur),
        Err(MqSnapshotError::InvalidHeadSha {
            pr: 2,
            detail: "current_head 's2-unrecorded' missing from seen_heads".into(),
        })
    );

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

    // Every MqSnapshotError variant formats its exact Display string
    let all_errs: [(MqSnapshotError, &str); 18] = [
        (
            MqSnapshotError::BlankRepo,
            "snapshot repo must be non-empty",
        ),
        (
            MqSnapshotError::BlankBaseSha,
            "snapshot base_sha must be non-empty",
        ),
        (
            MqSnapshotError::InvalidNextSeq(0),
            "snapshot next_seq must be in 1..u64::MAX, got 0",
        ),
        (
            MqSnapshotError::InvalidBatchEpoch(u64::MAX),
            "snapshot batch_epoch must be < u64::MAX, got 18446744073709551615",
        ),
        (
            MqSnapshotError::HotfixActorsExceeded { count: 65, max: 64 },
            "snapshot hotfix_actors 65 exceeds cap 64",
        ),
        (
            MqSnapshotError::HotfixDenialsExceeded {
                count: 257,
                max: 256,
            },
            "snapshot hotfix_denials 257 exceeds cap 256",
        ),
        (
            MqSnapshotError::ClosedTombstonesExceeded {
                count: 1025,
                max: 1024,
            },
            "snapshot closed_prs 1025 exceeds cap 1024",
        ),
        (
            MqSnapshotError::SeenHeadsExceeded {
                pr: 1,
                count: 65,
                max: 64,
            },
            "snapshot PR #1 seen_heads 65 exceeds cap 64",
        ),
        (
            MqSnapshotError::TrackedPrsExceeded {
                count: 1025,
                max: 1024,
            },
            "snapshot tracked PR count 1025 exceeds cap 1024",
        ),
        (
            MqSnapshotError::ClosedPrStillActive(1),
            "snapshot closed PR #1 also appears in active state",
        ),
        (
            MqSnapshotError::ReconcileRequiredPrQueued(1),
            "snapshot PR #1 is in reconcile_required and still queued",
        ),
        (
            MqSnapshotError::OrphanSeenHeads(1),
            "snapshot PR #1 has seen_heads without active or closed tracking",
        ),
        (
            MqSnapshotError::PrKeyMismatch {
                key: 1,
                entry_pr: 2,
            },
            "snapshot entries key 1 != entry.pr_number 2",
        ),
        (
            MqSnapshotError::InvalidEntry(MqEntryError::MissingReceipt(1)),
            "snapshot entry failed gate: PR #1 missing prah-quorum receipt (N23)",
        ),
        (
            MqSnapshotError::InvalidEnqueuedSeq {
                pr: 1,
                seq: 0,
                next_seq: 2,
            },
            "snapshot PR #1 enqueued_seq 0 outside 1..2",
        ),
        (
            MqSnapshotError::DuplicateEnqueuedSeq { pr: 2, seq: 1 },
            "snapshot PR #2 reuses enqueued_seq 1",
        ),
        (
            MqSnapshotError::EntryHeadMismatch {
                pr: 1,
                entry_head: "a".into(),
                current_head: Some("b".into()),
            },
            "snapshot PR #1 entry head 'a' != current_head Some(\"b\")",
        ),
        (
            MqSnapshotError::InvalidHeadSha {
                pr: 1,
                detail: "blank".into(),
            },
            "snapshot PR #1 invalid head SHA: blank",
        ),
    ];
    for (err, expected) in all_errs {
        assert_eq!(err.to_string(), expected);
    }
}
