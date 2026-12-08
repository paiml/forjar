use super::{MqEntryError as E, MqPriority as P, MqSnapshotError, *};

fn good_entry(pr: u64, sha: &str) -> MqEntry {
    MqEntry {
        pr_number: pr,
        head_sha: sha.into(),
        priority: P::Normal,
        enqueued_seq: 0,
        pmat_ticket: Some("PMAT-1579".into()),
        receipt: Some(QuorumReceipt {
            reviewed_sha: sha.into(),
            lane_models: vec!["haiku".into(), "sonnet".into(), "opus".into()],
            author_model: "gemini-4-neon-medium".into(),
            waived: false,
        }),
    }
}

#[test]
fn snapshot_deserialization_validates_every_fail_closed_invariant() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]);
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(1, "s1"),
        requested_hotfix_by: None,
    })
    .expect("e1");
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(2, "s2"),
        requested_hotfix_by: None,
    })
    .expect("e2");
    let mut val: serde_json::Value = serde_json::to_value(&mq).expect("to_value");

    // 1. Mixed-case hotfix_actors and hotfix_denials are normalized and deduped on load
    val["hotfix_actors"] = serde_json::json!(["NoahGift", "  Arbiter-Cop ", ""]);
    val["hotfix_denials"] = serde_json::json!([[1, "Rogue-Bot"], [1, "rogue-bot "]]);
    let mut loaded: MergeQueueState = serde_json::from_value(val.clone()).expect("norm-ok");
    assert_eq!(loaded.hotfix_denials(), &[(1, "rogue-bot".into())]);
    loaded
        .apply_event(MqEvent::Enqueue {
            entry: good_entry(3, "s3"),
            requested_hotfix_by: Some("noahgift".into()),
        })
        .expect("hotfix-after-load");
    assert_eq!(loaded.ordered_queue()[0].pr_number, 3);
    assert_eq!(loaded.ordered_queue()[0].priority, P::Hotfix);

    // 2. next_seq == 0 rejected (InvalidNextSeq)
    let mut zero_next = val.clone();
    zero_next["next_seq"] = serde_json::json!(0);
    assert!(serde_json::from_value::<MergeQueueState>(zero_next).is_err());

    // 3. Invalid entry (missing receipt) rejected (InvalidEntry)
    let mut bad_receipt = val.clone();
    bad_receipt["entries"]["1"]["receipt"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<MergeQueueState>(bad_receipt).is_err());

    // 4. enqueued_seq == 0 and enqueued_seq >= next_seq rejected (InvalidEnqueuedSeq)
    let mut seq_zero = val.clone();
    seq_zero["entries"]["1"]["enqueued_seq"] = serde_json::json!(0);
    assert!(serde_json::from_value::<MergeQueueState>(seq_zero).is_err());
    let mut seq_oob = val.clone();
    seq_oob["next_seq"] = serde_json::json!(2);
    assert!(serde_json::from_value::<MergeQueueState>(seq_oob).is_err());

    // 5. Duplicate enqueued_seq across distinct entries rejected (DuplicateEnqueuedSeq)
    let mut dup_seq = val.clone();
    dup_seq["entries"]["2"]["enqueued_seq"] = serde_json::json!(1);
    assert!(serde_json::from_value::<MergeQueueState>(dup_seq).is_err());

    // 6. Mismatched map key vs entry.pr_number rejected (PrKeyMismatch)
    let mut bad_key = val.clone();
    let e1 = bad_key["entries"]["1"].clone();
    bad_key["entries"] = serde_json::json!({ "99": e1 });
    assert!(serde_json::from_value::<MergeQueueState>(bad_key).is_err());

    // 7. Queued entry head in retired_shas rejected (EntryHeadStale)
    let mut bad_retired = val.clone();
    bad_retired["retired_shas"] = serde_json::json!({ "1": ["s1"] });
    assert!(serde_json::from_value::<MergeQueueState>(bad_retired).is_err());

    // 8. Queued entry head conflicting with latest_head rejected (EntryHeadStale)
    let mut bad_latest = val.clone();
    bad_latest["latest_head"]["1"] = serde_json::json!("s1-newer");
    assert!(serde_json::from_value::<MergeQueueState>(bad_latest).is_err());

    // 9. Queued entry head conflicting with synced_head rejected (EntryHeadStale)
    let mut bad_synced = val.clone();
    bad_synced["synced_head"] = serde_json::json!({ "1": "s1-other" });
    assert!(serde_json::from_value::<MergeQueueState>(bad_synced).is_err());

    // 9b. Unqueued PR with latest_head or synced_head in retired_shas rejected (EntryHeadStale)
    let mut bad_unqueued_latest = val.clone();
    bad_unqueued_latest["latest_head"]["55"] = serde_json::json!("s55-old");
    bad_unqueued_latest["retired_shas"] = serde_json::json!({ "55": ["s55-old"] });
    assert!(serde_json::from_value::<MergeQueueState>(bad_unqueued_latest).is_err());
    let mut bad_unqueued_synced = val.clone();
    bad_unqueued_synced["synced_head"] = serde_json::json!({ "55": "s55-old" });
    bad_unqueued_synced["retired_shas"] = serde_json::json!({ "55": ["s55-old"] });
    assert!(serde_json::from_value::<MergeQueueState>(bad_unqueued_synced).is_err());

    // 10. hotfix_denials exceeding MAX_HOTFIX_DENIALS rejected (HotfixDenialsExceeded)
    let mut bad_denials = val.clone();
    let over_denials: Vec<(u64, String)> = (0..=MAX_HOTFIX_DENIALS)
        .map(|i| (1, format!("bot-{i}")))
        .collect();
    bad_denials["hotfix_denials"] = serde_json::json!(over_denials);
    assert!(serde_json::from_value::<MergeQueueState>(bad_denials).is_err());

    // 11. retired_shas per PR exceeding MAX_RETIRED_SHAS_PER_PR rejected (RetiredShasExceeded)
    let mut bad_ret_cap = val.clone();
    let over_ret: Vec<String> = (0..=MAX_RETIRED_SHAS_PER_PR)
        .map(|i| format!("old-{i}"))
        .collect();
    bad_ret_cap["retired_shas"] = serde_json::json!({ "99": over_ret });
    assert!(serde_json::from_value::<MergeQueueState>(bad_ret_cap).is_err());

    // 12. Tracked PR count exceeding MAX_TRACKED_PRS rejected (TrackedPrsExceeded)
    let mut bad_pr_cap = val;
    let mut many_latest = serde_json::Map::new();
    for i in 1..=(MAX_TRACKED_PRS + 1) {
        many_latest.insert(i.to_string(), serde_json::json!(format!("s{i}")));
    }
    bad_pr_cap["latest_head"] = serde_json::Value::Object(many_latest);
    assert!(serde_json::from_value::<MergeQueueState>(bad_pr_cap).is_err());

    // Display coverage for every MqSnapshotError variant
    let errs = [
        MqSnapshotError::InvalidNextSeq(0),
        MqSnapshotError::PrKeyMismatch {
            key: 99,
            entry_pr: 1,
        },
        MqSnapshotError::InvalidEntry(E::MissingReceipt(1)),
        MqSnapshotError::InvalidEnqueuedSeq {
            pr: 1,
            seq: 5,
            next_seq: 2,
        },
        MqSnapshotError::DuplicateEnqueuedSeq { pr: 2, seq: 1 },
        MqSnapshotError::EntryHeadStale {
            pr: 1,
            entry_head: "a".into(),
            expected: "b".into(),
        },
        MqSnapshotError::HotfixDenialsExceeded {
            count: MAX_HOTFIX_DENIALS + 1,
            max: MAX_HOTFIX_DENIALS,
        },
        MqSnapshotError::RetiredShasExceeded {
            pr: 1,
            count: MAX_RETIRED_SHAS_PER_PR + 1,
            max: MAX_RETIRED_SHAS_PER_PR,
        },
        MqSnapshotError::TrackedPrsExceeded {
            count: MAX_TRACKED_PRS + 1,
            max: MAX_TRACKED_PRS,
        },
    ];
    assert!(errs.iter().all(|e| !e.to_string().is_empty()));
}

#[test]
fn hotfix_denials_retired_shas_and_fail_closed_pr_cap_are_bounded() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]);
    // Bound hotfix_denials at MAX_HOTFIX_DENIALS (FIFO drop oldest)
    for i in 0..(MAX_HOTFIX_DENIALS + 10) {
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(1, "s1"),
            requested_hotfix_by: Some(format!("attacker-{i}")),
        })
        .expect("enqueue");
    }
    assert_eq!(mq.hotfix_denials().len(), MAX_HOTFIX_DENIALS);
    assert_eq!(mq.hotfix_denials()[0], (1, "attacker-10".into()));

    // Bound retired_shas per PR at MAX_RETIRED_SHAS_PER_PR (bounded 64-head FIFO window)
    for i in 0..(MAX_RETIRED_SHAS_PER_PR + 5) {
        mq.apply_event(MqEvent::Synchronize {
            pr_number: 2,
            before_sha: None,
            new_head_sha: format!("sha-{i}"),
        })
        .expect("sync");
    }
    let val = serde_json::to_value(&mq).expect("val");
    assert_eq!(
        val["retired_shas"]["2"].as_array().expect("arr").len(),
        MAX_RETIRED_SHAS_PER_PR
    );

    // PrClosed removes queued entry, denials, and retired history for that PR
    let ep_before = mq.batch_epoch();
    mq.apply_event(MqEvent::PrClosed { pr_number: 1 })
        .expect("close-1");
    assert_eq!(mq.batch_epoch(), ep_before + 1);
    assert!(mq.ordered_queue().is_empty());
    assert!(mq.hotfix_denials().is_empty());
    mq.apply_event(MqEvent::PrClosed { pr_number: 2 })
        .expect("close-2");
    let after = serde_json::to_value(&mq).expect("after");
    assert!(after["retired_shas"].get("2").is_none());
    assert!(after["latest_head"].get("2").is_none());

    // Fail-closed tracked PR cap: mix of open synced-only PR #1 (with retired SHA + denial)
    // and queued PRs #2..=MAX_TRACKED_PRS; 1025th untracked PR is rejected without evicting PR #1
    let mut full = MergeQueueState::new("paiml/forjar", "base0", &[]);
    full.apply_event(MqEvent::Enqueue {
        entry: good_entry(1, "s1-old"),
        requested_hotfix_by: Some("rogue".into()),
    })
    .expect("p1");
    full.apply_event(MqEvent::Synchronize {
        pr_number: 1,
        before_sha: Some("s1-old".into()),
        new_head_sha: "s1-new".into(),
    })
    .expect("p1-sync");
    for i in 2..=(MAX_TRACKED_PRS as u64) {
        full.apply_event(MqEvent::Enqueue {
            entry: good_entry(i, &format!("sha-{i}")),
            requested_hotfix_by: None,
        })
        .expect("fill");
    }
    let overflow_pr = (MAX_TRACKED_PRS as u64) + 1;
    let expected_full = Err(E::QueueFull {
        pr: overflow_pr,
        max: MAX_TRACKED_PRS,
    });
    assert_eq!(
        full.apply_event(MqEvent::Enqueue {
            entry: good_entry(overflow_pr, "sha-over"),
            requested_hotfix_by: None,
        }),
        expected_full
    );
    assert_eq!(
        full.apply_event(MqEvent::Synchronize {
            pr_number: overflow_pr,
            before_sha: None,
            new_head_sha: "sha-over".into(),
        }),
        expected_full
    );
    assert_eq!(
        full.apply_event(MqEvent::ReconcileHead {
            pr_number: overflow_pr,
            authoritative_head_sha: "sha-over".into(),
        }),
        expected_full
    );
    // Open inactive PR #1 kept its retired SHA guard and hotfix denial intact
    assert!(matches!(
        full.apply_event(MqEvent::Enqueue {
            entry: good_entry(1, "s1-old"),
            requested_hotfix_by: None,
        }),
        Err(E::StaleHeadSha { pr: 1, .. })
    ));
    assert_eq!(full.hotfix_denials(), &[(1, "rogue".into())]);
    // Snapshot round-trip stays valid at capacity
    let rt: MergeQueueState =
        serde_json::from_str(&serde_json::to_string(&full).expect("ser")).expect("de-at-cap");
    assert_eq!(rt.ordered_queue().len(), MAX_TRACKED_PRS - 1);
    // Closing PR #1 frees a slot so overflow_pr is accepted
    full.apply_event(MqEvent::PrClosed { pr_number: 1 })
        .expect("close-1-free");
    full.apply_event(MqEvent::Enqueue {
        entry: good_entry(overflow_pr, "sha-over"),
        requested_hotfix_by: None,
    })
    .expect("overflow-accepted-after-close");
}
