use super::{MqEntryError as E, MqPriority as P, *};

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

fn assert_snapshot_err(val: serde_json::Value, expected_substr: &str) {
    let err = serde_json::from_value::<MergeQueueState>(val)
        .expect_err("expected snapshot rejection")
        .to_string();
    assert!(
        err.contains(expected_substr),
        "expected '{expected_substr}' in '{err}'"
    );
}

#[test]
fn snapshot_deserialization_validates_every_fail_closed_invariant() {
    // 1. Empty snapshot tests InvalidNextSeq (0 and u64::MAX) and InvalidBatchEpoch (u64::MAX)
    let empty_val =
        serde_json::to_value(MergeQueueState::new("paiml/forjar", "base0", &[])).expect("empty");
    let mut zero_next = empty_val.clone();
    zero_next["next_seq"] = serde_json::json!(0);
    assert_snapshot_err(zero_next, "next_seq must be in 1..u64::MAX, got 0");
    let mut max_next = empty_val.clone();
    max_next["next_seq"] = serde_json::json!(u64::MAX);
    assert_snapshot_err(max_next, "next_seq must be in 1..u64::MAX");
    let mut max_epoch = empty_val;
    max_epoch["batch_epoch"] = serde_json::json!(u64::MAX);
    assert_snapshot_err(max_epoch, "batch_epoch must be < u64::MAX");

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

    // 2. Mixed-case hotfix_actors and hotfix_denials are normalized and deduped on load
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

    // 3. InvalidEntry (missing receipt)
    let mut bad_receipt = val.clone();
    bad_receipt["entries"]["1"]["receipt"] = serde_json::Value::Null;
    assert_snapshot_err(bad_receipt, "entry failed gate");

    // 4. InvalidEnqueuedSeq (0 and >= next_seq)
    let mut seq_zero = val.clone();
    seq_zero["entries"]["1"]["enqueued_seq"] = serde_json::json!(0);
    assert_snapshot_err(seq_zero, "enqueued_seq 0 outside");
    let mut seq_oob = val.clone();
    seq_oob["next_seq"] = serde_json::json!(2);
    assert_snapshot_err(seq_oob, "enqueued_seq 2 outside 1..2");

    // 5. DuplicateEnqueuedSeq
    let mut dup_seq = val.clone();
    dup_seq["entries"]["2"]["enqueued_seq"] = serde_json::json!(1);
    assert_snapshot_err(dup_seq, "reuses enqueued_seq 1");

    // 6. PrKeyMismatch
    let mut bad_key = val.clone();
    let e1 = bad_key["entries"]["1"].clone();
    bad_key["entries"] = serde_json::json!({ "99": e1 });
    assert_snapshot_err(bad_key, "entries key 99 != entry.pr_number 1");

    // 7. EntryHeadStale: queued entry in retired_shas, conflicting latest_head, conflicting synced_head
    let mut bad_retired = val.clone();
    bad_retired["retired_shas"] = serde_json::json!({ "1": ["s1"] });
    assert_snapshot_err(bad_retired, "conflicts with 'non-retired head'");
    let mut bad_latest = val.clone();
    bad_latest["latest_head"]["1"] = serde_json::json!("s1-newer");
    assert_snapshot_err(bad_latest, "conflicts with 's1-newer'");
    let mut bad_synced = val.clone();
    bad_synced["synced_head"] = serde_json::json!({ "1": "s1-other" });
    assert_snapshot_err(bad_synced, "conflicts with 's1-other'");

    // 8. Unqueued head map checks: retired, blank, and synced_head != latest_head
    let mut unqueued_ret_latest = val.clone();
    unqueued_ret_latest["latest_head"]["55"] = serde_json::json!("s55-old");
    unqueued_ret_latest["retired_shas"] = serde_json::json!({ "55": ["s55-old"] });
    assert_snapshot_err(unqueued_ret_latest, "non-retired latest_head");
    let mut unqueued_ret_synced = val.clone();
    unqueued_ret_synced["synced_head"] = serde_json::json!({ "55": "s55-old" });
    unqueued_ret_synced["retired_shas"] = serde_json::json!({ "55": ["s55-old"] });
    assert_snapshot_err(unqueued_ret_synced, "non-retired synced_head");
    let mut blank_synced = val.clone();
    blank_synced["synced_head"] = serde_json::json!({ "55": "  " });
    assert_snapshot_err(blank_synced, "non-blank synced_head");
    let mut blank_latest = val.clone();
    blank_latest["latest_head"]["55"] = serde_json::json!("");
    assert_snapshot_err(blank_latest, "non-blank latest_head");
    let mut mismatch_synced = val.clone();
    mismatch_synced["latest_head"]["55"] = serde_json::json!("s55-a");
    mismatch_synced["synced_head"] = serde_json::json!({ "55": "s55-b" });
    assert_snapshot_err(mismatch_synced, "conflicts with 's55-a'");

    // 9. Collection caps: HotfixActorsExceeded, HotfixDenialsExceeded, RetiredShasExceeded, TrackedPrsExceeded
    let mut bad_actors = val.clone();
    bad_actors["hotfix_actors"] = serde_json::json!((0..=MAX_HOTFIX_ACTORS)
        .map(|i| format!("a{i}"))
        .collect::<Vec<_>>());
    assert_snapshot_err(bad_actors, "hotfix_actors");
    let mut bad_denials = val.clone();
    bad_denials["hotfix_denials"] = serde_json::json!((0..=MAX_HOTFIX_DENIALS)
        .map(|i| (1u64, format!("bot-{i}")))
        .collect::<Vec<_>>());
    assert_snapshot_err(bad_denials, "hotfix_denials");
    let mut bad_ret_cap = val.clone();
    bad_ret_cap["retired_shas"] = serde_json::json!({
        "99": (0..=MAX_RETIRED_SHAS_PER_PR).map(|i| format!("old-{i}")).collect::<Vec<_>>()
    });
    assert_snapshot_err(bad_ret_cap, "retired_shas");
    let mut bad_pr_cap = val;
    let mut many_latest = serde_json::Map::new();
    for i in 1..=(MAX_TRACKED_PRS + 1) {
        many_latest.insert(i.to_string(), serde_json::json!(format!("s{i}")));
    }
    bad_pr_cap["latest_head"] = serde_json::Value::Object(many_latest);
    assert_snapshot_err(bad_pr_cap, "tracked PR count");
}

#[test]
fn hotfix_denials_retired_shas_and_fail_closed_pr_cap_are_bounded() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]);
    for i in 0..(MAX_HOTFIX_DENIALS + 10) {
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(1, "s1"),
            requested_hotfix_by: Some(format!("attacker-{i}")),
        })
        .expect("enqueue");
    }
    assert_eq!(mq.hotfix_denials().len(), MAX_HOTFIX_DENIALS);
    assert_eq!(mq.hotfix_denials()[0], (1, "attacker-10".into()));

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
    // Gate-rejected Enqueue for untracked overflow PR at capacity must NOT add 1025th PR
    let mut bad_over = good_entry(overflow_pr, "sha-over-bad");
    bad_over.receipt = None;
    assert_eq!(
        full.apply_event(MqEvent::Enqueue {
            entry: bad_over,
            requested_hotfix_by: None,
        }),
        Err(E::MissingReceipt(overflow_pr))
    );
    let full_val = serde_json::to_value(&full).expect("val-full");
    assert!(full_val["latest_head"]
        .get(overflow_pr.to_string())
        .is_none());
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
