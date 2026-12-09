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
        hotfix_actors: vec!["arbiter-cop".into()],
        hotfix_denials: vec![(1, "rogue".into()), (2, "<blank>".into())],
        batch_epoch: 3,
        entries: BTreeMap::from([(1, valid_entry(1, "s1", 1))]),
        current_head: BTreeMap::from([(1, "s1".into()), (2, "s2".into())]),
        seen_heads: BTreeMap::from([
            (1, vec!["s1-old".into(), "s1".into()]),
            (2, vec!["s2".into()]),
            (9, vec!["s9-closed".into()]),
        ]),
        reconcile_required: BTreeSet::from([2]),
        closed_prs: vec![9],
        next_seq: 2,
    }
}

#[test]
fn live_state_serde_roundtrip_and_strict_json_refusals() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).expect("mq");
    for (pr, sha, by) in [
        (10, "sha-10", Some("arbiter-cop")),
        (11, "sha-11", Some("  ")),
        (12, "sha-12", None),
        (13, "sha-13", None),
    ] {
        mq.apply_event(MqEvent::Enqueue {
            entry: valid_entry(pr, sha, 0),
            requested_hotfix_by: by.map(str::to_owned),
        })
        .expect("enq");
    }
    assert_eq!(
        mq.apply_event(MqEvent::Synchronize {
            pr_number: 12,
            before_sha: Some("wrong".into()),
            new_head_sha: "sha-12-v2".into(),
        }),
        Err(MqEntryError::ReconcileRequired(12))
    );
    mq.apply_event(MqEvent::PrClosed { pr_number: 13 })
        .expect("close-13");

    let json = serde_json::to_string(&mq).expect("serialize");
    let back: MergeQueueState = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(back, mq);

    let mut val: serde_json::Value = serde_json::from_str(&json).expect("json-val");
    val["bogus_field"] = serde_json::json!(true);
    assert!(serde_json::from_value::<MergeQueueState>(val)
        .unwrap_err()
        .to_string()
        .contains("bogus_field"));

    // Cross-field semantic violations fail closed through live serde_json::from_str
    let mut bad_head: serde_json::Value = serde_json::from_str(&json).expect("json-val-2");
    bad_head["current_head"]["10"] = serde_json::json!("sha-10-drifted");
    bad_head["seen_heads"]["10"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!("sha-10-drifted"));
    assert!(
        serde_json::from_str::<MergeQueueState>(&serde_json::to_string(&bad_head).unwrap())
            .unwrap_err()
            .to_string()
            .contains(
                "snapshot PR #10 entry head 'sha-10' != current_head Some(\"sha-10-drifted\")"
            )
    );
    let mut bad_closed: serde_json::Value = serde_json::from_str(&json).expect("json-val-3");
    bad_closed["closed_prs"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!(10));
    assert!(
        serde_json::from_str::<MergeQueueState>(&serde_json::to_string(&bad_closed).unwrap())
            .unwrap_err()
            .to_string()
            .contains("snapshot closed PR #10 also appears in active state")
    );

    // Duplicate JSON map keys in entries, current_head, seen_heads & duplicate reconcile_required fail closed
    for (pat, rep, needle) in [
        (
            "\"entries\":{\"10\":",
            "\"entries\":{\"10\":{\"pr_number\":999,\"head_sha\":\"\",\"priority\":\"normal\",\"enqueued_seq\":0,\"pmat_ticket\":null,\"receipt\":null},\"10\":",
            "duplicate map key 10",
        ),
        (
            "\"current_head\":{\"10\":\"sha-10\"",
            "\"current_head\":{\"10\":\"bogus\",\"10\":\"sha-10\"",
            "duplicate map key 10",
        ),
        (
            "\"seen_heads\":{\"10\":[\"sha-10\"]",
            "\"seen_heads\":{\"10\":[\"bogus\"],\"10\":[\"sha-10\"]",
            "duplicate map key 10",
        ),
        (
            "\"reconcile_required\":[12]",
            "\"reconcile_required\":[12,12]",
            "duplicate set element 12",
        ),
    ] {
        let mutated = json.replacen(pat, rep, 1);
        assert_ne!(mutated, json, "json missing pattern {pat}");
        assert!(serde_json::from_str::<MergeQueueState>(&mutated).unwrap_err().to_string().contains(needle));
    }
    assert!(MergeQueueState::try_from(valid_raw()).is_ok());
}

fn assert_err(mutate: impl FnOnce(&mut RawMergeQueueState), expected: MqSnapshotError) {
    let mut raw = valid_raw();
    mutate(&mut raw);
    assert_eq!(MergeQueueState::try_from(raw), Err(expected));
}

#[test]
fn rejects_every_scalar_and_capacity_snapshot_defect() {
    assert_err(|r| r.repo = "  ".into(), MqSnapshotError::BlankRepo);
    assert_err(|r| r.base_sha = "".into(), MqSnapshotError::BlankBaseSha);
    for bad_seq in [0, u64::MAX] {
        assert_err(
            |r| r.next_seq = bad_seq,
            MqSnapshotError::InvalidNextSeq(bad_seq),
        );
    }
    assert_err(
        |r| r.batch_epoch = u64::MAX,
        MqSnapshotError::InvalidBatchEpoch(u64::MAX),
    );
    assert_err(
        |r| r.hotfix_actors = vec!["a".into(); MAX_HOTFIX_ACTORS + 1],
        MqSnapshotError::HotfixActorsExceeded {
            count: MAX_HOTFIX_ACTORS + 1,
            max: MAX_HOTFIX_ACTORS,
        },
    );
    assert_err(
        |r| r.hotfix_denials = vec![(1, "x".into()); MAX_HOTFIX_DENIALS + 1],
        MqSnapshotError::HotfixDenialsExceeded {
            count: MAX_HOTFIX_DENIALS + 1,
            max: MAX_HOTFIX_DENIALS,
        },
    );
    assert_err(
        |r| r.closed_prs = (1000..=(1000 + MAX_CLOSED_TOMBSTONES as u64)).collect(),
        MqSnapshotError::ClosedTombstonesExceeded {
            count: MAX_CLOSED_TOMBSTONES + 1,
            max: MAX_CLOSED_TOMBSTONES,
        },
    );
    assert_err(
        |r| {
            r.seen_heads.insert(
                1,
                (0..=MAX_SEEN_HEADS_PER_PR)
                    .map(|i| format!("sha-{i}"))
                    .collect(),
            );
        },
        MqSnapshotError::SeenHeadsExceeded {
            pr: 1,
            count: MAX_SEEN_HEADS_PER_PR + 1,
            max: MAX_SEEN_HEADS_PER_PR,
        },
    );
    assert_err(
        |r| {
            for pr in 100..(100 + MAX_TRACKED_PRS as u64) {
                r.reconcile_required.insert(pr);
            }
        },
        MqSnapshotError::TrackedPrsExceeded {
            count: MAX_TRACKED_PRS + 2,
            max: MAX_TRACKED_PRS,
        },
    );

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
    assert_err(
        |r| r.closed_prs.push(1),
        MqSnapshotError::ClosedPrStillActive(1),
    );
    assert_err(
        |r| {
            r.current_head.insert(3, "s3".into());
            r.seen_heads.insert(3, vec!["s3".into()]);
            r.closed_prs.push(3);
        },
        MqSnapshotError::ClosedPrStillActive(3),
    );
    assert_err(
        |r| {
            r.reconcile_required.insert(1);
        },
        MqSnapshotError::ReconcileRequiredPrQueued(1),
    );
    assert_err(
        |r| {
            r.seen_heads.insert(77, vec!["s77".into()]);
        },
        MqSnapshotError::OrphanSeenHeads(77),
    );

    // Blank SHA in seen_heads, blank SHA in current_head, current_head absent from seen_heads (exact detail)
    assert_err(
        |r| r.seen_heads.get_mut(&1).expect("1").push("  ".into()),
        MqSnapshotError::InvalidHeadSha {
            pr: 1,
            detail: "blank SHA in seen_heads".into(),
        },
    );
    assert_err(
        |r| {
            r.current_head.insert(2, " ".into());
        },
        MqSnapshotError::InvalidHeadSha {
            pr: 2,
            detail: "blank SHA in current_head".into(),
        },
    );
    assert_err(
        |r| {
            r.current_head.insert(2, "s2-unrecorded".into());
        },
        MqSnapshotError::InvalidHeadSha {
            pr: 2,
            detail: "current_head 's2-unrecorded' missing from seen_heads".into(),
        },
    );

    // Entry map key mismatch, failed entry gate, out-of-range seq, duplicate seq, head mismatch
    use MqSnapshotError as E;
    assert_err(
        |r| {
            r.entries.insert(1, valid_entry(99, "s1", 1));
        },
        E::PrKeyMismatch {
            key: 1,
            entry_pr: 99,
        },
    );
    assert_err(
        |r| r.entries.get_mut(&1).expect("1").receipt = None,
        E::InvalidEntry(MqEntryError::MissingReceipt(1)),
    );
    for seq in [0, 2] {
        assert_err(
            |r| r.entries.get_mut(&1).expect("1").enqueued_seq = seq,
            E::InvalidEnqueuedSeq {
                pr: 1,
                seq,
                next_seq: 2,
            },
        );
    }
    assert_err(
        |r| {
            r.next_seq = 5;
            r.reconcile_required.remove(&2);
            r.entries.insert(2, valid_entry(2, "s2", 1));
        },
        E::DuplicateEnqueuedSeq { pr: 2, seq: 1 },
    );
    assert_err(
        |r| {
            let e = r.entries.get_mut(&1).expect("1");
            e.head_sha = "s1-old".into();
            e.receipt.as_mut().expect("r").reviewed_sha = "s1-old".into();
        },
        E::EntryHeadMismatch {
            pr: 1,
            entry_head: "s1-old".into(),
            current_head: Some("s1".into()),
        },
    );

    // Empty seen_heads, non-canonical actors, and duplicate list entries fail closed uniformly
    assert_err(
        |r| {
            r.seen_heads.insert(77, vec![]);
        },
        E::InvalidHeadSha {
            pr: 77,
            detail: "empty seen_heads list".into(),
        },
    );
    for bad in ["", " ", "Arbiter-Cop"] {
        assert_err(
            |r| r.hotfix_actors.push(bad.into()),
            E::InvalidActor {
                field: "hotfix_actors",
                actor: bad.into(),
            },
        );
    }
    assert_err(
        |r| r.hotfix_denials.push((3, "Rogue".into())),
        E::InvalidActor {
            field: "hotfix_denials",
            actor: "Rogue".into(),
        },
    );
    assert_err(
        |r| r.hotfix_actors.push("arbiter-cop".into()),
        E::DuplicateEntry {
            field: "hotfix_actors",
            detail: "arbiter-cop".into(),
        },
    );
    assert_err(
        |r| r.hotfix_denials.push((1, "rogue".into())),
        E::DuplicateEntry {
            field: "hotfix_denials",
            detail: "PR #1 actor 'rogue'".into(),
        },
    );
    assert_err(
        |r| r.closed_prs.push(9),
        E::DuplicateEntry {
            field: "closed_prs",
            detail: "PR #9".into(),
        },
    );
    assert_err(
        |r| r.seen_heads.get_mut(&1).expect("1").push("s1".into()),
        E::DuplicateEntry {
            field: "seen_heads",
            detail: "PR #1 SHA 's1'".into(),
        },
    );

    // Every MqSnapshotError variant formats its exact Display string
    let all_errs: [(E, &str); 20] = [
        (E::BlankRepo, "snapshot repo must be non-empty"),
        (E::BlankBaseSha, "snapshot base_sha must be non-empty"),
        (
            E::InvalidNextSeq(0),
            "snapshot next_seq must be in 1..u64::MAX, got 0",
        ),
        (
            E::InvalidBatchEpoch(u64::MAX),
            "snapshot batch_epoch must be < u64::MAX, got 18446744073709551615",
        ),
        (
            E::HotfixActorsExceeded { count: 65, max: 64 },
            "snapshot hotfix_actors 65 exceeds cap 64",
        ),
        (
            E::HotfixDenialsExceeded {
                count: 257,
                max: 256,
            },
            "snapshot hotfix_denials 257 exceeds cap 256",
        ),
        (
            E::ClosedTombstonesExceeded {
                count: 1025,
                max: 1024,
            },
            "snapshot closed_prs 1025 exceeds cap 1024",
        ),
        (
            E::SeenHeadsExceeded {
                pr: 1,
                count: 65,
                max: 64,
            },
            "snapshot PR #1 seen_heads 65 exceeds cap 64",
        ),
        (
            E::TrackedPrsExceeded {
                count: 1025,
                max: 1024,
            },
            "snapshot tracked PR count 1025 exceeds cap 1024",
        ),
        (
            E::ClosedPrStillActive(1),
            "snapshot closed PR #1 also appears in active state",
        ),
        (
            E::ReconcileRequiredPrQueued(1),
            "snapshot PR #1 is in reconcile_required and still queued",
        ),
        (
            E::OrphanSeenHeads(1),
            "snapshot PR #1 has seen_heads without active or closed tracking",
        ),
        (
            E::PrKeyMismatch {
                key: 1,
                entry_pr: 2,
            },
            "snapshot entries key 1 != entry.pr_number 2",
        ),
        (
            E::InvalidEntry(MqEntryError::MissingReceipt(1)),
            "snapshot entry failed gate: PR #1 missing prah-quorum receipt (N23)",
        ),
        (
            E::InvalidEnqueuedSeq {
                pr: 1,
                seq: 0,
                next_seq: 2,
            },
            "snapshot PR #1 enqueued_seq 0 outside 1..2",
        ),
        (
            E::DuplicateEnqueuedSeq { pr: 2, seq: 1 },
            "snapshot PR #2 reuses enqueued_seq 1",
        ),
        (
            E::EntryHeadMismatch {
                pr: 1,
                entry_head: "a".into(),
                current_head: Some("b".into()),
            },
            "snapshot PR #1 entry head 'a' != current_head Some(\"b\")",
        ),
        (
            E::InvalidHeadSha {
                pr: 1,
                detail: "blank".into(),
            },
            "snapshot PR #1 invalid head SHA: blank",
        ),
        (
            E::InvalidActor {
                field: "hotfix_actors",
                actor: "Bad".into(),
            },
            "snapshot hotfix_actors contains invalid actor 'Bad'",
        ),
        (
            E::DuplicateEntry {
                field: "closed_prs",
                detail: "PR #9".into(),
            },
            "snapshot closed_prs contains duplicate entry: PR #9",
        ),
    ];
    for (err, expected) in all_errs {
        assert_eq!(err.to_string(), expected);
    }
}
