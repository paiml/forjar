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

fn enq(
    mq: &mut MergeQueueState,
    pr: u64,
    sha: &str,
    hotfix: Option<&str>,
) -> Result<(), MqEntryError> {
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(pr, sha),
        requested_hotfix_by: hotfix.map(str::to_owned),
    })
}

#[test]
fn priority_fifo_ordering_n22_hotfix_guard_and_fail_closed_actor_cap() {
    let mut raw_actors = vec!["Arbiter-Cop"; MAX_HOTFIX_ACTORS + 10];
    raw_actors.push("  ");
    raw_actors.push("NoahGift");
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &raw_actors).expect("dedup-ok");
    assert_eq!(mq.hotfix_actors().len(), 2);
    assert!(mq.hotfix_actors().contains("arbiter-cop"));
    assert!(mq.hotfix_actors().contains("noahgift"));

    let many_owned: Vec<String> = (0..(MAX_HOTFIX_ACTORS + 5))
        .map(|i| format!("actor-{i:03}"))
        .collect();
    let many_refs: Vec<&str> = many_owned.iter().map(String::as_str).collect();
    assert_eq!(
        MergeQueueState::new("paiml/forjar", "base0", &many_refs),
        Err(MqEntryError::TooManyHotfixActors {
            count: MAX_HOTFIX_ACTORS + 5,
            max: MAX_HOTFIX_ACTORS,
        })
    );

    enq(&mut mq, 10, "s10", None).expect("e10");
    let ep_before_unauth = mq.batch_epoch();
    enq(&mut mq, 11, "s11", Some(" Rogue-Bot ")).expect("e11");
    assert_eq!(mq.batch_epoch(), ep_before_unauth);
    enq(&mut mq, 11, "s11", Some("   ")).expect("e11-blank");
    assert_eq!(
        mq.hotfix_denials(),
        &[(11, "rogue-bot".to_owned()), (11, "<blank>".to_owned())]
    );

    enq(&mut mq, 12, "s12", Some(" NOAHGIFT ")).expect("e12");
    assert_eq!(mq.batch_epoch(), ep_before_unauth + 1);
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

    // Same-head priority upgrade (Normal -> Hotfix) bumps epoch and keeps enqueued_seq
    let seq10 = mq
        .ordered_queue()
        .iter()
        .find(|e| e.pr_number == 10)
        .expect("p10")
        .enqueued_seq;
    let ep_before_upgrade = mq.batch_epoch();
    enq(&mut mq, 10, "s10", Some("arbiter-cop")).expect("upgrade-10");
    assert_eq!(mq.batch_epoch(), ep_before_upgrade + 1);
    let p10 = mq
        .ordered_queue()
        .into_iter()
        .find(|e| e.pr_number == 10)
        .expect("p10-after");
    assert_eq!(
        (p10.priority, p10.enqueued_seq),
        (MqPriority::Hotfix, seq10)
    );

    // Same-head re-enqueue preserves Hotfix & seq even when rogue requests hotfix
    let seq12 = mq
        .ordered_queue()
        .iter()
        .find(|e| e.pr_number == 12)
        .expect("p12")
        .enqueued_seq;
    let ep_same = mq.batch_epoch();
    enq(&mut mq, 12, "s12", Some("rogue-2")).expect("same-head");
    assert_eq!(mq.batch_epoch(), ep_same);
    let p12 = mq
        .ordered_queue()
        .into_iter()
        .find(|e| e.pr_number == 12)
        .expect("p12-after");
    assert_eq!(
        (p12.priority, p12.enqueued_seq),
        (MqPriority::Hotfix, seq12)
    );

    // Synchronize to s12-v2 ejects Hotfix PR #12 and bumps epoch; re-enqueue resets to Normal
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 12,
        before_sha: Some("s12".into()),
        new_head_sha: "s12-v2".into(),
    })
    .expect("sync-12");
    assert_eq!(mq.batch_epoch(), ep_same + 1);
    enq(&mut mq, 12, "s12-v2", None).expect("reenq-12");
    let order_after: Vec<(u64, MqPriority)> = mq
        .ordered_queue()
        .iter()
        .map(|e| (e.pr_number, e.priority))
        .collect();
    assert_eq!(
        order_after,
        vec![
            (10, MqPriority::Hotfix),
            (11, MqPriority::Normal),
            (12, MqPriority::Normal),
        ]
    );
}

#[test]
fn c18_synchronize_current_head_reconcile_base_pushed_and_eject() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).expect("mq");

    // Synchronize on fresh PR retires before_sha and pins current_head
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 5,
        before_sha: Some("s5-orig".into()),
        new_head_sha: "s5-new".into(),
    })
    .expect("sync5");
    assert!(mq.is_retired(5, "s5-orig"));

    // Gate-failing enqueue on unqueued PR must NOT admit an entry or touch hotfix_denials
    let mut bad_same_head = good_entry(5, "s5-new");
    bad_same_head.receipt = None;
    assert_eq!(
        mq.apply_event(MqEvent::Enqueue {
            entry: bad_same_head,
            requested_hotfix_by: Some("rogue-pre-gate".into()),
        }),
        Err(MqEntryError::MissingReceipt(5))
    );
    assert!(mq.ordered_queue().is_empty());
    assert!(mq.hotfix_denials().is_empty());

    // Valid enqueue at s5-new succeeds and keeps current_head="s5-new" pinned
    enq(&mut mq, 5, "s5-new", None).expect("enq5");
    for stale_or_unseen in ["s5-orig", "s5-unseen-valid"] {
        assert_eq!(
            enq(&mut mq, 5, stale_or_unseen, None),
            Err(MqEntryError::StaleHeadSha {
                pr: 5,
                submitted: stale_or_unseen.into(),
                latest: "s5-new".into(),
            })
        );
    }

    // Gate-failing same-head enqueue on queued PR must NOT alter receipt, epoch, or denials
    let ep_before_bad = mq.batch_epoch();
    let expected_receipt = mq.ordered_queue()[0].receipt.clone();
    let mut bad_same = good_entry(5, "s5-new");
    bad_same.receipt = None;
    assert_eq!(
        mq.apply_event(MqEvent::Enqueue {
            entry: bad_same,
            requested_hotfix_by: Some("rogue-queued".into()),
        }),
        Err(MqEntryError::MissingReceipt(5))
    );
    assert_eq!(mq.batch_epoch(), ep_before_bad);
    assert_eq!(mq.ordered_queue().len(), 1);
    assert_eq!(mq.ordered_queue()[0].receipt, expected_receipt);
    assert!(!mq.is_retired(5, "s5-new"));
    assert!(mq.hotfix_denials().is_empty());

    // Synchronize to s5-v2 ejects queued s5-new and retires s5-new
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 5,
        before_sha: Some("s5-new".into()),
        new_head_sha: "s5-v2".into(),
    })
    .expect("sync-v2");
    assert!(mq.ordered_queue().is_empty());
    assert_eq!(mq.batch_epoch(), ep_before_bad + 1);

    // Late out-of-order Synchronize with mismatched before_sha OR retired target without matching before is ignored
    for before in [Some("wrong-before".into()), None] {
        mq.apply_event(MqEvent::Synchronize {
            pr_number: 5,
            before_sha: before,
            new_head_sha: "s5-new".into(),
        })
        .expect("late-noop");
    }
    assert_eq!(
        enq(&mut mq, 5, "s5-new", None),
        Err(MqEntryError::StaleHeadSha {
            pr: 5,
            submitted: "s5-new".into(),
            latest: "s5-v2".into(),
        })
    );

    // Explicit force-push revert (before_sha == current_head) unretires s5-new
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 5,
        before_sha: Some("s5-v2".into()),
        new_head_sha: "s5-new".into(),
    })
    .expect("revert");
    enq(&mut mq, 5, "s5-new", None).expect("enq-reverted");

    // ReconcileHead authoritatively resets to retired s5-v2
    mq.apply_event(MqEvent::ReconcileHead {
        pr_number: 5,
        authoritative_head_sha: "s5-v2".into(),
    })
    .expect("reconcile");
    assert!(mq.ordered_queue().is_empty());
    enq(&mut mq, 5, "s5-v2", None).expect("enq-reconciled");

    // Blank Synchronize, ReconcileHead, and BasePushed are no-ops; real BasePushed bumps once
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
    assert_eq!((mq.batch_epoch(), mq.base_sha.as_str()), (ep, "base0"));
    mq.apply_event(MqEvent::BasePushed {
        new_base_sha: "base1".into(),
    })
    .expect("base1");
    mq.apply_event(MqEvent::BasePushed {
        new_base_sha: "base1".into(),
    })
    .expect("base1-dup");
    assert_eq!((mq.batch_epoch(), mq.base_sha.as_str()), (ep + 1, "base1"));

    // Eject removes queued entry (bumps epoch) and is a no-op when not queued
    mq.apply_event(MqEvent::Eject { pr_number: 5 })
        .expect("eject");
    assert!(mq.ordered_queue().is_empty());
    assert_eq!(mq.batch_epoch(), ep + 2);
    mq.apply_event(MqEvent::Eject { pr_number: 5 })
        .expect("eject-absent");
    assert_eq!(mq.batch_epoch(), ep + 2);
}

#[test]
fn pr_closed_tombstone_reopen_reconcile_and_sync_before_sha_guards() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).expect("mq");
    enq(&mut mq, 6, "s6-v1", None).expect("enq6");

    // Blank before_sha does NOT retire the blank string while still advancing head
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 6,
        before_sha: Some("   ".into()),
        new_head_sha: "s6-v2".into(),
    })
    .expect("sync-blank-before");
    assert!(!mq.is_retired(6, "   "));
    assert!(mq.is_retired(6, "s6-v1"));
    assert!(mq.ordered_queue().is_empty());

    // Equal before_sha == new_head_sha must NOT retire new_head_sha
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 6,
        before_sha: Some("s6-v2".into()),
        new_head_sha: "s6-v2".into(),
    })
    .expect("sync-same-before");
    assert!(!mq.is_retired(6, "s6-v2"));
    enq(&mut mq, 6, "s6-v2", None).expect("enq-after-same-before");

    // PrClosed tombstones PR #6: late/replayed Enqueue (even w/ valid receipt) fails closed with
    // PrClosed, late Synchronize is ignored, and duplicate PrClosed is a no-op
    let ep_pre = mq.batch_epoch();
    mq.apply_event(MqEvent::PrClosed { pr_number: 6 })
        .expect("close6");
    assert_eq!(mq.batch_epoch(), ep_pre + 1);
    mq.apply_event(MqEvent::PrClosed { pr_number: 6 })
        .expect("close6-dup");
    assert_eq!(mq.batch_epoch(), ep_pre + 1);
    assert_eq!(
        enq(&mut mq, 6, "s6-v1", Some("rogue")),
        Err(MqEntryError::PrClosed(6))
    );
    assert_eq!(
        enq(&mut mq, 6, "s6-v2", None),
        Err(MqEntryError::PrClosed(6))
    );
    assert!(mq.hotfix_denials().is_empty());
    mq.apply_event(MqEvent::Synchronize {
        pr_number: 6,
        before_sha: Some("s6-v2".into()),
        new_head_sha: "s6-v3".into(),
    })
    .expect("sync-while-closed-ignored");
    assert_eq!(
        enq(&mut mq, 6, "s6-v3", None),
        Err(MqEntryError::PrClosed(6))
    );

    // Authoritative ReconcileHead on a genuinely reopened PR clears tombstone & pins live head
    mq.apply_event(MqEvent::ReconcileHead {
        pr_number: 6,
        authoritative_head_sha: "s6-reopened".into(),
    })
    .expect("reconcile-reopen");
    assert_eq!(
        enq(&mut mq, 6, "s6-v1", None),
        Err(MqEntryError::StaleHeadSha {
            pr: 6,
            submitted: "s6-v1".into(),
            latest: "s6-reopened".into(),
        })
    );
    enq(&mut mq, 6, "s6-reopened", None).expect("enq-reopened");
}

#[test]
fn capacity_cap_fifo_bounds_65_plus_push_freshness_and_sequence_exhaustion() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).expect("mq");
    for pr in 1..=(MAX_TRACKED_PRS as u64) {
        enq(&mut mq, pr, &format!("sha-{pr}"), None).expect("fill");
    }
    let over = (MAX_TRACKED_PRS as u64) + 1;
    let full = Err(MqEntryError::QueueFull {
        pr: over,
        max: MAX_TRACKED_PRS,
    });
    assert_eq!(enq(&mut mq, over, "sha-over", None), full);
    assert_eq!(
        mq.apply_event(MqEvent::Synchronize {
            pr_number: over,
            before_sha: None,
            new_head_sha: "sha-over".into(),
        }),
        full
    );
    assert_eq!(
        mq.apply_event(MqEvent::ReconcileHead {
            pr_number: over,
            authoritative_head_sha: "sha-over".into(),
        }),
        full
    );

    // PrClosed on active PR #1 frees active capacity, preserves hotfix_denials, and tombstones #1
    enq(&mut mq, 1, "sha-1", Some("rogue-1")).expect("deny1");
    let ep_before_close = mq.batch_epoch();
    mq.apply_event(MqEvent::PrClosed { pr_number: 1 })
        .expect("close1");
    assert_eq!(mq.batch_epoch(), ep_before_close + 1);
    assert!(mq.hotfix_denials().contains(&(1, "rogue-1".to_owned())));
    assert_eq!(
        enq(&mut mq, 1, "sha-1", None),
        Err(MqEntryError::PrClosed(1))
    );
    enq(&mut mq, over, "sha-over", None).expect("fits-now");

    // FIFO eviction + deduplication for MAX_HOTFIX_DENIALS (256)
    let mut denials_mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).unwrap();
    enq(&mut denials_mq, 1, "s1", Some("actor-0")).expect("d0");
    enq(&mut denials_mq, 1, "s1", Some(" ACTOR-0 ")).expect("d0-dup");
    assert_eq!(denials_mq.hotfix_denials().len(), 1);
    for i in 1..=(MAX_HOTFIX_DENIALS + 4) {
        enq(&mut denials_mq, 1, "s1", Some(&format!("actor-{i}"))).expect("d-fill");
    }
    assert_eq!(denials_mq.hotfix_denials().len(), MAX_HOTFIX_DENIALS);
    assert_eq!(denials_mq.hotfix_denials()[0], (1, "actor-5".to_owned()));

    // >64 Synchronize pushes evict oldest retired_shas FIFO, YET h-0 STILL fails C-18 via current_head!
    let mut ret_mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).unwrap();
    enq(&mut ret_mq, 7, "h-0", None).expect("h0");
    let last = MAX_RETIRED_SHAS_PER_PR + 4;
    for step in 1..=last {
        ret_mq
            .apply_event(MqEvent::Synchronize {
                pr_number: 7,
                before_sha: Some(format!("h-{}", step - 1)),
                new_head_sha: format!("h-{step}"),
            })
            .expect("sync-step");
    }
    assert_eq!(
        ret_mq.retired_shas.get(&7).map(Vec::len),
        Some(MAX_RETIRED_SHAS_PER_PR)
    );
    assert!(!ret_mq.is_retired(7, "h-0"));
    assert_eq!(
        enq(&mut ret_mq, 7, "h-0", None),
        Err(MqEntryError::StaleHeadSha {
            pr: 7,
            submitted: "h-0".into(),
            latest: format!("h-{last}"),
        })
    );
    // Late out-of-order Synchronize referencing evicted h-0 -> h-1 is also ignored via current_head
    ret_mq
        .apply_event(MqEvent::Synchronize {
            pr_number: 7,
            before_sha: Some("h-0".into()),
            new_head_sha: "h-1".into(),
        })
        .expect("late-evicted-sync-ignored");
    assert_eq!(
        ret_mq.current_head.get(&7).map(String::as_str),
        Some(format!("h-{last}").as_str())
    );

    // Bounded FIFO closed_prs tombstones (MAX_CLOSED_TOMBSTONES)
    let mut closed_mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).unwrap();
    for pr in 1..=((MAX_CLOSED_TOMBSTONES as u64) + 3) {
        closed_mq
            .apply_event(MqEvent::PrClosed { pr_number: pr })
            .expect("close");
    }
    assert_eq!(closed_mq.closed_prs.len(), MAX_CLOSED_TOMBSTONES);
    assert!(closed_mq.is_closed((MAX_CLOSED_TOMBSTONES as u64) + 3));
    assert!(!closed_mq.is_closed(1));

    // Sequence exhaustion fails closed without mutating entries or hotfix_denials
    let mut exhausted = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).unwrap();
    exhausted.next_seq = u64::MAX;
    assert_eq!(
        enq(&mut exhausted, 1, "s1", Some("rogue")),
        Err(MqEntryError::SequenceExhausted)
    );
    assert!(exhausted.ordered_queue().is_empty());
    assert!(exhausted.hotfix_denials().is_empty());
}
