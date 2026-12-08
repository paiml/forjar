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

#[test]
fn priority_fifo_out_of_pr_order_and_batch_truncation() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop", "NoahGift"]);
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(20, "s20"),
        requested_hotfix_by: None,
    })
    .expect("e20");
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(10, "s10"),
        requested_hotfix_by: Some("rogue-bot".into()),
    })
    .expect("e10");
    assert_eq!(mq.hotfix_denials(), &[(10, "rogue-bot".into())]);
    // Redelivery of rogue hotfix (different casing) does not duplicate denial or change seq
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(10, "s10"),
        requested_hotfix_by: Some("Rogue-Bot".into()),
    })
    .expect("e10-redeliver");
    assert_eq!(mq.hotfix_denials().len(), 1);
    // Same-head Normal -> Hotfix upgrade bumps batch_epoch
    let ep_before_upgrade = mq.batch_epoch();
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(20, "s20"),
        requested_hotfix_by: Some("arbiter-cop".into()),
    })
    .expect("e20-upgrade");
    assert_eq!(mq.batch_epoch(), ep_before_upgrade + 1);
    // Denied hotfix on an already-Hotfix same-head PR records denial and preserves Hotfix
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(20, "s20"),
        requested_hotfix_by: Some("untrusted-actor".into()),
    })
    .expect("e20-denied-hotfix-keeps-hotfix");
    assert!(mq
        .hotfix_denials()
        .contains(&(20, "untrusted-actor".into())));
    assert_eq!(
        mq.ordered_queue()
            .iter()
            .find(|e| e.pr_number == 20)
            .expect("pr20")
            .priority,
        P::Hotfix
    );

    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(30, "s30"),
        requested_hotfix_by: None,
    })
    .expect("e30");
    let epoch_before_hotfix = mq.batch_epoch();
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(15, "s15"),
        requested_hotfix_by: Some("noahgift".into()),
    })
    .expect("e15");
    assert_eq!(mq.batch_epoch(), epoch_before_hotfix + 1);
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(15, "s15"),
        requested_hotfix_by: None,
    })
    .expect("e15-redeliver");
    let order: Vec<(u64, P)> = mq
        .ordered_queue()
        .into_iter()
        .map(|e| (e.pr_number, e.priority))
        .collect();
    assert_eq!(
        order,
        vec![
            (20, P::Hotfix),
            (15, P::Hotfix),
            (10, P::Normal),
            (30, P::Normal),
        ]
    );
    assert_eq!(mq.form_batch(0).len(), 0);
    assert_eq!(mq.form_batch(1).len(), 1);
    assert_eq!(mq.form_batch(2)[1].pr_number, 15);
}

#[test]
fn synchronize_reenqueue_stale_sha_and_reconcile_recovery() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]);
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(20, "s20-a"),
        requested_hotfix_by: None,
    })
    .expect("e20");
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(10, "s10-a"),
        requested_hotfix_by: None,
    })
    .expect("e10");
    assert_eq!(mq.batch_epoch(), 0);

    // Same-SHA Synchronize and BasePushed are no-ops
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 20,
        before_sha: None,
        new_head_sha: "s20-a".into(),
    })
    .expect("sync-noop");
    mq.apply_event(MqEvent::BasePushed {
        new_base_sha: "base0".into(),
    })
    .expect("base-noop");
    assert_eq!(mq.batch_epoch(), 0);

    // Re-enqueue with a new head moves PR 20 to back of FIFO and bumps epoch
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(20, "s20-b"),
        requested_hotfix_by: None,
    })
    .expect("e20-b");
    assert_eq!(mq.batch_epoch(), 1);
    assert_eq!(
        mq.ordered_queue()
            .iter()
            .map(|e| e.pr_number)
            .collect::<Vec<_>>(),
        vec![10, 20]
    );

    // Rejected Enqueue for a NEW head retires the old head so delayed old Enqueue fails
    let mut bad_new = good_entry(10, "s10-b");
    bad_new.receipt = None;
    assert_eq!(
        mq.apply_event(MqEvent::Enqueue {
            entry: bad_new,
            requested_hotfix_by: None,
        }),
        Err(E::MissingReceipt(10))
    );
    assert_eq!(mq.batch_epoch(), 2);
    assert_eq!(
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(10, "s10-a"),
            requested_hotfix_by: None,
        }),
        Err(E::StaleHeadSha {
            pr: 10,
            submitted: "s10-a".into(),
            latest: "s10-b".into(),
        })
    );

    // Synchronize(before_sha: None) against a retired head is ignored and cannot leak stale head
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 10,
        before_sha: None,
        new_head_sha: "s10-a".into(),
    })
    .expect("sync-retired-none-ignored");
    assert_eq!(
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(10, "s10-a"),
            requested_hotfix_by: None,
        }),
        Err(E::StaleHeadSha {
            pr: 10,
            submitted: "s10-a".into(),
            latest: "s10-b".into(),
        })
    );

    // ReconcileHead recovers from a lost Synchronize after force-push back to a retired SHA
    mq.apply_event(MqEvent::ReconcileHead {
        pr_number: 10,
        authoritative_head_sha: "s10-a".into(),
    })
    .expect("reconcile-10-a");
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(10, "s10-a"),
        requested_hotfix_by: None,
    })
    .expect("e10-a-recovered");

    // Synchronize with matching before_sha also un-retires and bumps epoch
    let ep_before_revert = mq.batch_epoch();
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 20,
        before_sha: Some("s20-b".into()),
        new_head_sha: "s20-a".into(),
    })
    .expect("sync-20-revert");
    assert_eq!(mq.batch_epoch(), ep_before_revert + 1);
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(20, "s20-a"),
        requested_hotfix_by: None,
    })
    .expect("e20-a-after-revert");

    // Synchronize before first Enqueue rejects delayed older SHA
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 77,
        before_sha: None,
        new_head_sha: "s77-b".into(),
    })
    .expect("sync-77");
    assert!(matches!(
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(77, "s77-a"),
            requested_hotfix_by: None,
        }),
        Err(E::StaleHeadSha { pr: 77, .. })
    ));

    // BasePushed, Eject, and serde round-trip
    let ep_before_base = mq.batch_epoch();
    mq.apply_event(MqEvent::BasePushed {
        new_base_sha: "base1".into(),
    })
    .expect("base1");
    assert_eq!(mq.batch_epoch(), ep_before_base + 1);
    mq.apply_event(MqEvent::Eject { pr_number: 20 })
        .expect("eject-20");
    mq.apply_event(MqEvent::Eject { pr_number: 999 })
        .expect("eject-noop");
    let json = serde_json::to_string(&mq).expect("ser");
    let back: MergeQueueState = serde_json::from_str(&json).expect("de");
    assert_eq!(back, mq);
}

#[test]
fn snapshot_deserialization_validates_gates_normalizes_actors_and_checks_invariants() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]);
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(1, "s1"),
        requested_hotfix_by: None,
    })
    .expect("e1");
    let mut val: serde_json::Value = serde_json::to_value(&mq).expect("to_value");

    // Mixed-case hotfix_actors in stored snapshot are normalized on deserialize
    val["hotfix_actors"] = serde_json::json!(["NoahGift", "  Arbiter-Cop "]);
    let mut loaded: MergeQueueState = serde_json::from_value(val.clone()).expect("norm-ok");
    loaded
        .apply_event(MqEvent::Enqueue {
            entry: good_entry(2, "s2"),
            requested_hotfix_by: Some("noahgift".into()),
        })
        .expect("hotfix-after-load");
    assert_eq!(loaded.ordered_queue()[0].pr_number, 2);
    assert_eq!(loaded.ordered_queue()[0].priority, P::Hotfix);

    // Invalid entry (missing receipt) in snapshot is rejected fail-closed
    let mut bad_receipt = val.clone();
    bad_receipt["entries"]["1"]["receipt"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<MergeQueueState>(bad_receipt).is_err());

    // Tampered next_seq <= entry.enqueued_seq is rejected
    let mut bad_seq = val.clone();
    bad_seq["next_seq"] = serde_json::json!(1);
    assert!(serde_json::from_value::<MergeQueueState>(bad_seq).is_err());

    // Mismatched entries map key vs entry.pr_number is rejected
    let mut bad_key = val.clone();
    let e1 = bad_key["entries"]["1"].clone();
    bad_key["entries"] = serde_json::json!({ "99": e1 });
    assert!(serde_json::from_value::<MergeQueueState>(bad_key).is_err());

    // Queued entry whose head is in retired_shas is rejected
    let mut bad_retired = val.clone();
    bad_retired["retired_shas"] = serde_json::json!({ "1": ["s1"] });
    assert!(serde_json::from_value::<MergeQueueState>(bad_retired).is_err());

    // Excess hotfix_denials beyond MAX_HOTFIX_DENIALS is rejected
    let mut bad_denials = val;
    let over: Vec<(u64, String)> = (0..=MAX_HOTFIX_DENIALS)
        .map(|i| (1, format!("bot-{i}")))
        .collect();
    bad_denials["hotfix_denials"] = serde_json::json!(over);
    assert!(serde_json::from_value::<MergeQueueState>(bad_denials).is_err());
}

#[test]
fn hotfix_denials_retired_shas_and_pr_closed_pruning_are_bounded() {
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

    // Bound retired_shas per PR at MAX_RETIRED_SHAS_PER_PR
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

    // Queue capacity cap rejects new active PRs at MAX_TRACKED_PRS and stays serializable
    let mut full = MergeQueueState::new("paiml/forjar", "base0", &[]);
    for i in 1..=(MAX_TRACKED_PRS as u64) {
        full.apply_event(MqEvent::Enqueue {
            entry: good_entry(i, &format!("sha-{i}")),
            requested_hotfix_by: None,
        })
        .expect("fill");
    }
    let overflow_pr = (MAX_TRACKED_PRS as u64) + 1;
    assert_eq!(
        full.apply_event(MqEvent::Enqueue {
            entry: good_entry(overflow_pr, "sha-over"),
            requested_hotfix_by: None,
        }),
        Err(E::QueueFull {
            pr: overflow_pr,
            max: MAX_TRACKED_PRS,
        })
    );
    // Synchronize for an untracked PR when queue is full must not break snapshot cap
    full.apply_event(MqEvent::Synchronize {
        pr_number: overflow_pr,
        before_sha: None,
        new_head_sha: "sha-over".into(),
    })
    .expect("sync-at-cap");
    let rt: MergeQueueState =
        serde_json::from_str(&serde_json::to_string(&full).expect("ser")).expect("de-at-cap");
    assert_eq!(rt.ordered_queue().len(), MAX_TRACKED_PRS);
}

#[test]
fn entry_gate_n23_c25_rejects_every_invalid_case_and_blank_heads() {
    let mut no_t = good_entry(1, "s1");
    no_t.pmat_ticket = None;
    assert_eq!(validate_entry_gate(&no_t), Err(E::MissingPmatTicket(1)));
    let mut bad_t = good_entry(1, "s1");
    bad_t.pmat_ticket = Some("not-a-ticket".into());
    assert!(matches!(
        validate_entry_gate(&bad_t),
        Err(E::InvalidPmatTicket { pr: 1, .. })
    ));
    let mut hash_t = good_entry(1, "s1");
    hash_t.pmat_ticket = Some("#1579".into());
    assert!(validate_entry_gate(&hash_t).is_ok());

    let mut no_r = good_entry(2, "s2");
    no_r.receipt = None;
    assert_eq!(validate_entry_gate(&no_r), Err(E::MissingReceipt(2)));
    let mut waived = good_entry(3, "s3");
    waived.receipt.as_mut().expect("r").waived = true;
    assert_eq!(validate_entry_gate(&waived), Err(E::WaivedReceipt(3)));
    let mut dup_lanes = good_entry(4, "s4");
    dup_lanes.receipt.as_mut().expect("r").lane_models =
        vec!["opus".into(), "Opus ".into(), "OPUS".into()];
    assert_eq!(
        validate_entry_gate(&dup_lanes),
        Err(E::InsufficientLanes { pr: 4, lanes: 1 })
    );
    let mut empty_author = good_entry(5, "s5");
    empty_author.receipt.as_mut().expect("r").author_model = "   ".into();
    assert_eq!(
        validate_entry_gate(&empty_author),
        Err(E::EmptyAuthorModel(5))
    );
    let mut self_rev = good_entry(6, "s6");
    self_rev.receipt.as_mut().expect("r").lane_models[0] = " GEMINI-4-NEON-MEDIUM ".into();
    assert!(matches!(
        validate_entry_gate(&self_rev),
        Err(E::AuthorModelInQuorum { pr: 6, .. })
    ));
    let mut stale = good_entry(7, "s7");
    stale.receipt.as_mut().expect("r").reviewed_sha = "old".into();
    assert!(matches!(
        validate_entry_gate(&stale),
        Err(E::StaleReceiptSha { pr: 7, .. })
    ));
    for blank in ["", "  "] {
        let entry = good_entry(8, blank);
        assert!(matches!(
            validate_entry_gate(&entry),
            Err(E::StaleReceiptSha { pr: 8, .. })
        ));
    }
    let errs = [
        E::MissingReceipt(1),
        E::WaivedReceipt(2),
        E::InsufficientLanes { pr: 3, lanes: 2 },
        E::EmptyAuthorModel(4),
        E::AuthorModelInQuorum {
            pr: 5,
            model: "m".into(),
        },
        E::StaleReceiptSha {
            pr: 6,
            head: "a".into(),
            reviewed: "b".into(),
        },
        E::StaleHeadSha {
            pr: 7,
            submitted: "a".into(),
            latest: "b".into(),
        },
        E::MissingPmatTicket(8),
        E::InvalidPmatTicket {
            pr: 9,
            ticket: "x".into(),
        },
        E::QueueFull { pr: 10, max: 1024 },
    ];
    assert!(errs.iter().all(|e| !e.to_string().is_empty()));
}
