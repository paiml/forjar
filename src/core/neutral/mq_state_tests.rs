use super::*;
use crate::core::neutral::mq_state_types::QuorumReceipt;

fn good_entry(pr: u64, sha: &str) -> MqEntry {
    MqEntry {
        pr_number: pr,
        head_sha: sha.into(),
        priority: MqPriority::Normal,
        enqueued_seq: 0,
        pmat_ticket: Some("PMAT-1579".into()),
        receipt: Some(QuorumReceipt {
            reviewed_sha: sha.into(),
            lane_models: vec!["haiku".into(), "sonnet".into(), "opus".into()],
            author_model: "gemini-4-neon-high".into(),
            waived: false,
        }),
    }
}

#[test]
fn priority_fifo_ordering_n22_hotfix_guard_and_actor_dedup_before_cap() {
    // Deduplication runs BEFORE MAX_HOTFIX_ACTORS cap so duplicate inputs don't drop distinct actors
    let mut raw_actors = vec!["Arbiter-Cop"; MAX_HOTFIX_ACTORS + 10];
    raw_actors.push("  ");
    raw_actors.push("NoahGift");
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &raw_actors);
    assert_eq!(mq.hotfix_actors().len(), 2);
    assert!(mq.hotfix_actors().contains("arbiter-cop"));
    assert!(mq.hotfix_actors().contains("noahgift"));

    // Distinct actors beyond MAX_HOTFIX_ACTORS are deterministically capped
    let many_owned: Vec<String> = (0..(MAX_HOTFIX_ACTORS + 5))
        .map(|i| format!("actor-{i:03}"))
        .collect();
    let many_refs: Vec<&str> = many_owned.iter().map(String::as_str).collect();
    let capped = MergeQueueState::new("paiml/forjar", "base0", &many_refs);
    assert_eq!(capped.hotfix_actors().len(), MAX_HOTFIX_ACTORS);

    // Enqueue PR #10 (normal), PR #11 (unauthorized hotfix -> normal + denial), PR #12 (authorized hotfix)
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(10, "s10"),
        requested_hotfix_by: None,
    })
    .expect("e10");
    let ep_before_unauth = mq.batch_epoch();
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(11, "s11"),
        requested_hotfix_by: Some(" Rogue-Bot ".into()),
    })
    .expect("e11");
    assert_eq!(mq.batch_epoch(), ep_before_unauth);
    assert_eq!(mq.hotfix_denials(), &[(11, "rogue-bot".to_owned())]);

    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(12, "s12"),
        requested_hotfix_by: Some(" NOAHGIFT ".into()),
    })
    .expect("e12");
    assert!(mq.batch_epoch() > ep_before_unauth);

    let ordered: Vec<(u64, MqPriority)> = mq
        .ordered_queue()
        .iter()
        .map(|e| (e.pr_number, e.priority))
        .collect();
    assert_eq!(
        ordered,
        vec![
            (12, MqPriority::Hotfix),
            (10, MqPriority::Normal),
            (11, MqPriority::Normal),
        ]
    );
    let batch: Vec<u64> = mq.form_batch(2).iter().map(|e| e.pr_number).collect();
    assert_eq!(batch, vec![12, 10]);

    // Same-head re-enqueue preserves Hotfix priority & enqueued_seq even if rogue tries to re-request
    let seq12 = mq.ordered_queue()[0].enqueued_seq;
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(12, "s12"),
        requested_hotfix_by: Some("rogue-2".into()),
    })
    .expect("same-head");
    assert_eq!(mq.ordered_queue()[0].priority, MqPriority::Hotfix);
    assert_eq!(mq.ordered_queue()[0].enqueued_seq, seq12);

    // New head resets Hotfix to Normal unless re-authorized
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(12, "s12-v2"),
        requested_hotfix_by: None,
    })
    .expect("new-head");
    let order_after: Vec<(u64, MqPriority)> = mq
        .ordered_queue()
        .iter()
        .map(|e| (e.pr_number, e.priority))
        .collect();
    assert_eq!(
        order_after,
        vec![
            (10, MqPriority::Normal),
            (11, MqPriority::Normal),
            (12, MqPriority::Normal),
        ]
    );
}

#[test]
fn c18_synchronize_rejected_enqueue_reconcile_and_base_pushed() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]);

    // Synchronize before first enqueue pins synced_head; rejected enqueue on SAME head preserves it!
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 5,
        before_sha: None,
        new_head_sha: "s5-new".into(),
    })
    .expect("sync5");
    let mut bad_same_head = good_entry(5, "s5-new");
    bad_same_head.receipt = None;
    assert_eq!(
        mq.apply_event(MqEvent::Enqueue {
            entry: bad_same_head,
            requested_hotfix_by: None,
        }),
        Err(MqEntryError::MissingReceipt(5))
    );
    // Submitting stale s5-old MUST still be rejected because synced_head("s5-new") was preserved!
    assert_eq!(
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(5, "s5-old"),
            requested_hotfix_by: None,
        }),
        Err(MqEntryError::StaleHeadSha {
            pr: 5,
            submitted: "s5-old".into(),
            latest: "s5-new".into(),
        })
    );
    // Valid enqueue at s5-new succeeds
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(5, "s5-new"),
        requested_hotfix_by: None,
    })
    .expect("enq5");

    // Gate-failing enqueue at an unseen/older SHA OR same SHA while s5-new is queued
    // MUST NOT eject s5-new, retire s5-new, bump epoch, or discard authoritative synced_head
    mq.apply_event(MqEvent::ReconcileHead {
        pr_number: 5,
        authoritative_head_sha: "s5-new".into(),
    })
    .expect("rec-same");
    let ep_before_bad = mq.batch_epoch();
    for bad_sha in ["s5-unseen", "s5-new"] {
        let mut bad = good_entry(5, bad_sha);
        bad.receipt = None;
        assert_eq!(
            mq.apply_event(MqEvent::Enqueue {
                entry: bad,
                requested_hotfix_by: None,
            }),
            Err(MqEntryError::MissingReceipt(5))
        );
    }
    assert_eq!(mq.batch_epoch(), ep_before_bad);
    assert_eq!(mq.ordered_queue().len(), 1);
    assert_eq!(mq.ordered_queue()[0].head_sha, "s5-new");
    assert_eq!(mq.synced_head.get(&5).map(String::as_str), Some("s5-new"));
    assert_eq!(mq.latest_head.get(&5).map(String::as_str), Some("s5-new"));
    assert!(!mq.is_retired(5, "s5-new"));

    // Synchronize to s5-v2 ejects queued s5-new and retires s5-new
    let ep_before = mq.batch_epoch();
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 5,
        before_sha: Some("s5-new".into()),
        new_head_sha: "s5-v2".into(),
    })
    .expect("sync-v2");
    assert!(mq.ordered_queue().is_empty());
    assert!(mq.batch_epoch() > ep_before);

    // Late out-of-order Synchronize back to retired s5-new without matching before_sha is ignored
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 5,
        before_sha: Some("wrong-before".into()),
        new_head_sha: "s5-new".into(),
    })
    .expect("late-noop");
    assert_eq!(
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(5, "s5-new"),
            requested_hotfix_by: None,
        }),
        Err(MqEntryError::StaleHeadSha {
            pr: 5,
            submitted: "s5-new".into(),
            latest: "s5-v2".into(),
        })
    );

    // Explicit force-push revert (before_sha == latest_head) unretires s5-new
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 5,
        before_sha: Some("s5-v2".into()),
        new_head_sha: "s5-new".into(),
    })
    .expect("revert");
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(5, "s5-new"),
        requested_hotfix_by: None,
    })
    .expect("enq-reverted");

    // ReconcileHead authoritatively resets to retired s5-v2
    mq.apply_event(MqEvent::ReconcileHead {
        pr_number: 5,
        authoritative_head_sha: "s5-v2".into(),
    })
    .expect("reconcile");
    assert!(mq.ordered_queue().is_empty());
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(5, "s5-v2"),
        requested_hotfix_by: None,
    })
    .expect("enq-reconciled");

    // Blank Synchronize, ReconcileHead, and BasePushed are no-ops
    let ep = mq.batch_epoch();
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 5,
        before_sha: None,
        new_head_sha: "  ".into(),
    })
    .expect("blank-sync");
    mq.apply_event(MqEvent::ReconcileHead {
        pr_number: 5,
        authoritative_head_sha: "".into(),
    })
    .expect("blank-rec");
    mq.apply_event(MqEvent::BasePushed {
        new_base_sha: "  ".into(),
    })
    .expect("blank-base");
    assert_eq!(mq.batch_epoch(), ep);
    assert_eq!(mq.base_sha, "base0");

    // Real BasePushed bumps epoch; duplicate BasePushed is no-op
    mq.apply_event(MqEvent::BasePushed {
        new_base_sha: "base1".into(),
    })
    .expect("base1");
    assert_eq!(mq.base_sha, "base1");
    assert_eq!(mq.batch_epoch(), ep + 1);
    mq.apply_event(MqEvent::BasePushed {
        new_base_sha: "base1".into(),
    })
    .expect("base1-dup");
    assert_eq!(mq.batch_epoch(), ep + 1);

    // Eject removes queued entry and bumps epoch
    mq.apply_event(MqEvent::Eject { pr_number: 5 })
        .expect("eject");
    assert!(mq.ordered_queue().is_empty());
    assert_eq!(mq.batch_epoch(), ep + 2);
}

#[test]
fn capacity_cap_pr_closed_pruning_and_sequence_exhaustion() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]);
    for pr in 1..=(MAX_TRACKED_PRS as u64) {
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(pr, &format!("sha-{pr}")),
            requested_hotfix_by: None,
        })
        .expect("fill");
    }
    let over = (MAX_TRACKED_PRS as u64) + 1;
    assert_eq!(
        mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(over, "sha-over"),
            requested_hotfix_by: None,
        }),
        Err(MqEntryError::QueueFull {
            pr: over,
            max: MAX_TRACKED_PRS,
        })
    );
    assert_eq!(
        mq.apply_event(MqEvent::Synchronize {
            pr_number: over,
            before_sha: None,
            new_head_sha: "sha-over".into(),
        }),
        Err(MqEntryError::QueueFull {
            pr: over,
            max: MAX_TRACKED_PRS,
        })
    );

    // PrClosed clears entry, retired_shas, synced_head, latest_head, AND hotfix_denials
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(1, "sha-1"),
        requested_hotfix_by: Some("rogue-1".into()),
    })
    .expect("deny1");
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 1,
        before_sha: Some("sha-1".into()),
        new_head_sha: "sha-1-v2".into(),
    })
    .expect("sync1");
    assert!(mq.hotfix_denials().contains(&(1, "rogue-1".to_owned())));
    assert!(mq.is_retired(1, "sha-1"));
    assert_eq!(mq.synced_head.get(&1).map(String::as_str), Some("sha-1-v2"));

    mq.apply_event(MqEvent::PrClosed { pr_number: 1 })
        .expect("close1");
    assert!(!mq.hotfix_denials().iter().any(|(pr, _)| *pr == 1));
    assert!(!mq.retired_shas.contains_key(&1));
    assert!(!mq.synced_head.contains_key(&1));
    assert!(!mq.latest_head.contains_key(&1));
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(over, "sha-over"),
        requested_hotfix_by: None,
    })
    .expect("fits-now");

    // FIFO eviction + deduplication for MAX_HOTFIX_DENIALS (256)
    let mut denials_mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]);
    denials_mq
        .apply_event(MqEvent::Enqueue {
            entry: good_entry(1, "s1"),
            requested_hotfix_by: Some("actor-0".into()),
        })
        .expect("d0");
    denials_mq
        .apply_event(MqEvent::Enqueue {
            entry: good_entry(1, "s1"),
            requested_hotfix_by: Some(" ACTOR-0 ".into()),
        })
        .expect("d0-dup");
    assert_eq!(denials_mq.hotfix_denials().len(), 1);
    for i in 1..=(MAX_HOTFIX_DENIALS + 4) {
        denials_mq
            .apply_event(MqEvent::Enqueue {
                entry: good_entry(1, "s1"),
                requested_hotfix_by: Some(format!("actor-{i}")),
            })
            .expect("d-fill");
    }
    assert_eq!(denials_mq.hotfix_denials().len(), MAX_HOTFIX_DENIALS);
    assert_eq!(denials_mq.hotfix_denials()[0], (1, "actor-5".to_owned()));
    assert_eq!(
        denials_mq.hotfix_denials().last(),
        Some(&(1, format!("actor-{}", MAX_HOTFIX_DENIALS + 4)))
    );

    // FIFO eviction for MAX_RETIRED_SHAS_PER_PR (64)
    let mut ret_mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]);
    for step in 0..=(MAX_RETIRED_SHAS_PER_PR + 4) {
        ret_mq
            .apply_event(MqEvent::Enqueue {
                entry: good_entry(7, &format!("h-{step}")),
                requested_hotfix_by: None,
            })
            .expect("ret-step");
    }
    // h-0..=h-3 were evicted FIFO; h-4..=h-67 remain retired (64 entries); h-68 is latest_head
    assert_eq!(
        ret_mq.retired_shas.get(&7).map(Vec::len),
        Some(MAX_RETIRED_SHAS_PER_PR)
    );
    assert!(!ret_mq.is_retired(7, "h-0"));
    assert!(!ret_mq.is_retired(7, "h-3"));
    assert!(ret_mq.is_retired(7, "h-4"));
    assert_eq!(
        ret_mq.apply_event(MqEvent::Enqueue {
            entry: good_entry(7, "h-4"),
            requested_hotfix_by: None,
        }),
        Err(MqEntryError::StaleHeadSha {
            pr: 7,
            submitted: "h-4".into(),
            latest: format!("h-{}", MAX_RETIRED_SHAS_PER_PR + 4),
        })
    );

    // Sequence exhaustion fails closed without mutating entries or hotfix_denials
    let mut exhausted = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]);
    exhausted.next_seq = u64::MAX;
    assert_eq!(
        exhausted.apply_event(MqEvent::Enqueue {
            entry: good_entry(1, "s1"),
            requested_hotfix_by: Some("rogue".into()),
        }),
        Err(MqEntryError::SequenceExhausted)
    );
    assert!(exhausted.ordered_queue().is_empty());
    assert!(exhausted.hotfix_denials().is_empty());
}
