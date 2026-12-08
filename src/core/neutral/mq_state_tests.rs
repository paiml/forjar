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
    // Out of PR-number order (20 before 10) proves FIFO uses enqueued_seq, not PR number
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
    // Re-enqueue PR 30 as Normal after PR 10 to verify FIFO
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(30, "s30"),
        requested_hotfix_by: None,
    })
    .expect("e30");
    let epoch_before_hotfix = mq.batch_epoch();
    // Case-insensitive listed actor gets Hotfix and bumps batch_epoch to preempt
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(15, "s15"),
        requested_hotfix_by: Some("noahgift".into()),
    })
    .expect("e15");
    assert_eq!(mq.batch_epoch(), epoch_before_hotfix + 1);
    // Redelivering hotfix PR with None preserves Hotfix priority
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
fn synchronize_reenqueue_stale_sha_and_noop_epochs() {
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

    // Same-SHA Synchronize and BasePushed are no-ops on batch_epoch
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

    // Rejected re-enqueue (waived) evicts existing entry and bumps epoch
    let mut waived = good_entry(10, "s10-a");
    waived.receipt.as_mut().expect("r").waived = true;
    assert_eq!(
        mq.apply_event(MqEvent::Enqueue {
            entry: waived,
            requested_hotfix_by: None,
        }),
        Err(E::WaivedReceipt(10))
    );
    assert_eq!(mq.batch_epoch(), 2);
    assert_eq!(mq.ordered_queue().len(), 1);

    // Synchronize followed by delayed Enqueue with stale SHA is rejected (C-18)
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 20,
        before_sha: Some("s20-b".into()),
        new_head_sha: "s20-c".into(),
    })
    .expect("sync-c");
    assert_eq!(mq.batch_epoch(), 3);
    // Redelivered older Synchronize(s20-a) without matching before_sha is ignored
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 20,
        before_sha: None,
        new_head_sha: "s20-a".into(),
    })
    .expect("sync-old-ignored");
    assert_eq!(
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(20, "s20-b"),
            requested_hotfix_by: None,
        }),
        Err(E::StaleHeadSha {
            pr: 20,
            submitted: "s20-b".into(),
            latest: "s20-c".into(),
        })
    );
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

    // Re-enqueue 20@s20-c, then BasePushed, Eject (queued & no-op), and serde round-trip
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(20, "s20-c"),
        requested_hotfix_by: None,
    })
    .expect("e20-c");
    mq.apply_event(MqEvent::BasePushed {
        new_base_sha: "base1".into(),
    })
    .expect("base1");
    assert_eq!(mq.batch_epoch(), 4);
    mq.apply_event(MqEvent::Eject { pr_number: 20 })
        .expect("eject-20");
    assert_eq!(mq.batch_epoch(), 5);
    assert!(mq.ordered_queue().is_empty());
    mq.apply_event(MqEvent::Eject { pr_number: 999 })
        .expect("eject-noop");
    assert_eq!(mq.batch_epoch(), 5);

    // Regression: synced_head cleared on insert_entry so current head stays re-enqueueable after Eject
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 88,
        before_sha: None,
        new_head_sha: "a".into(),
    })
    .expect("sync-88-a");
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(88, "a"),
        requested_hotfix_by: None,
    })
    .expect("e88-a");
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(88, "b"),
        requested_hotfix_by: None,
    })
    .expect("e88-b");
    mq.apply_event(MqEvent::Eject { pr_number: 88 })
        .expect("eject-88");
    assert!(matches!(
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(88, "a"),
            requested_hotfix_by: None,
        }),
        Err(E::StaleHeadSha { pr: 88, .. })
    ));
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(88, "b"),
        requested_hotfix_by: None,
    })
    .expect("e88-b-reenqueue");

    // Force-push revert b -> a with matching before_sha un-retires a and evicts b
    let ep_before_revert = mq.batch_epoch();
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 88,
        before_sha: Some("b".into()),
        new_head_sha: "a".into(),
    })
    .expect("sync-88-revert");
    assert_eq!(mq.batch_epoch(), ep_before_revert + 1);
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(88, "a"),
        requested_hotfix_by: None,
    })
    .expect("e88-a-after-revert");

    let json = serde_json::to_string(&mq).expect("ser");
    let back: MergeQueueState = serde_json::from_str(&json).expect("de");
    assert_eq!(back, mq);
}

#[test]
fn entry_gate_n23_c25_rejects_every_invalid_case() {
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
    ];
    assert!(errs.iter().all(|e| !e.to_string().is_empty()));
}

#[test]
fn entry_gate_rejects_a_blank_head_even_when_the_receipt_matches_it() {
    for blank in ["", "  "] {
        let entry = MqEntry {
            pr_number: 1,
            head_sha: blank.into(),
            priority: MqPriority::Normal,
            enqueued_seq: 0,
            pmat_ticket: Some("PMAT-1".into()),
            receipt: Some(QuorumReceipt {
                reviewed_sha: blank.into(),
                lane_models: vec!["a".into(), "b".into(), "c".into()],
                author_model: "x".into(),
                waived: false,
            }),
        };
        assert!(matches!(
            validate_entry_gate(&entry),
            Err(MqEntryError::StaleReceiptSha { pr: 1, .. })
        ));
    }
}
