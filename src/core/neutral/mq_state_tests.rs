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
    enq_prio(mq, pr, sha, MqPriority::Normal, hotfix)
}

fn enq_prio(
    mq: &mut MergeQueueState,
    pr: u64,
    sha: &str,
    prio: MqPriority,
    hotfix: Option<&str>,
) -> Result<(), MqEntryError> {
    let mut entry = good_entry(pr, sha);
    entry.priority = prio;
    mq.apply_event(MqEvent::Enqueue {
        entry,
        requested_hotfix_by: hotfix.map(str::to_owned),
    })
}

fn sync(
    mq: &mut MergeQueueState,
    pr: u64,
    before: Option<&str>,
    new_head: &str,
) -> Result<(), MqEntryError> {
    mq.apply_event(MqEvent::Synchronize {
        pr_number: pr,
        before_sha: before.map(str::to_owned),
        new_head_sha: new_head.into(),
    })
}

fn reconcile(mq: &mut MergeQueueState, pr: u64, sha: &str) -> Result<(), MqEntryError> {
    mq.apply_event(MqEvent::ReconcileHead {
        pr_number: pr,
        authoritative_head_sha: sha.into(),
    })
}

fn reopen(mq: &mut MergeQueueState, pr: u64, sha: &str) -> Result<(), MqEntryError> {
    mq.apply_event(MqEvent::ReopenPr {
        pr_number: pr,
        authoritative_head_sha: sha.into(),
    })
}

fn assert_rec(res: Result<(), MqEntryError>, pr: u64) {
    assert_eq!(res, Err(MqEntryError::ReconcileRequired(pr)));
}

fn close_pr(mq: &mut MergeQueueState, pr: u64) {
    mq.apply_event(MqEvent::PrClosed { pr_number: pr })
        .expect("close-pr");
}

#[test]
fn priority_fifo_ordering_n22_hotfix_guard_and_fail_closed_actor_cap() {
    let mut raw_actors = vec!["Arbiter-Cop"; MAX_HOTFIX_ACTORS + 10];
    raw_actors.push("  ");
    raw_actors.push("NoahGift");
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &raw_actors).expect("dedup-ok");
    assert_eq!((mq.repo(), mq.base_sha()), ("paiml/forjar", "base0"));
    assert_eq!(mq.hotfix_actors().len(), 2);
    assert!(mq.hotfix_actors().contains("arbiter-cop") && mq.hotfix_actors().contains("noahgift"));

    let many_owned: Vec<String> = (0..(MAX_HOTFIX_ACTORS + 5))
        .map(|i| format!("actor-{i:03}"))
        .collect();
    let many_refs: Vec<&str> = many_owned.iter().map(String::as_str).collect();
    let exact_cap = MergeQueueState::new("paiml/forjar", "base0", &many_refs[..MAX_HOTFIX_ACTORS])
        .expect("exact-cap-accepted");
    assert_eq!(exact_cap.hotfix_actors().len(), MAX_HOTFIX_ACTORS);
    assert_eq!(
        MergeQueueState::new("paiml/forjar", "base0", &many_refs),
        Err(MqEntryError::TooManyHotfixActors {
            count: MAX_HOTFIX_ACTORS + 5,
            max: MAX_HOTFIX_ACTORS
        })
    );

    // Caller-supplied Hotfix priority without authorized actor is ignored -> stored as Normal
    enq_prio(&mut mq, 10, "s10", MqPriority::Hotfix, None).expect("e10");
    let ep_before_unauth = mq.batch_epoch();
    enq_prio(&mut mq, 11, "s11", MqPriority::Hotfix, Some(" Rogue-Bot ")).expect("e11");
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
            (11, MqPriority::Normal)
        ]
    );
    let batch: Vec<u64> = mq.form_batch(2).iter().map(|e| e.pr_number).collect();
    assert_eq!(batch, vec![12, 10]);

    // Same-head priority upgrade (Normal -> Hotfix) bumps epoch and keeps enqueued_seq
    let prio_seq = |s: &MergeQueueState, pr: u64| {
        let e = s
            .ordered_queue()
            .into_iter()
            .find(|e| e.pr_number == pr)
            .expect("pr");
        (e.priority, e.enqueued_seq)
    };
    let (_, seq10) = prio_seq(&mq, 10);
    let ep_before_upgrade = mq.batch_epoch();
    enq(&mut mq, 10, "s10", Some("arbiter-cop")).expect("upgrade-10");
    assert_eq!(mq.batch_epoch(), ep_before_upgrade + 1);
    assert_eq!(prio_seq(&mq, 10), (MqPriority::Hotfix, seq10));
    let (_, seq12) = prio_seq(&mq, 12);
    let ep_same = mq.batch_epoch();
    enq(&mut mq, 12, "s12", Some("rogue-2")).expect("same-head");
    assert_eq!(mq.batch_epoch(), ep_same);
    assert_eq!(prio_seq(&mq, 12), (MqPriority::Hotfix, seq12));

    // In-order Synchronize to s12-v2 ejects Hotfix PR #12 and bumps epoch; re-enqueue resets to Normal
    sync(&mut mq, 12, Some("s12"), "s12-v2").expect("sync-12");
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
fn c18_lineage_loss_reordered_revert_unknown_before_and_reconcile() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).expect("mq");

    // Initial Synchronize on untracked PR pins current_head without bumping batch_epoch
    assert_eq!(mq.batch_epoch(), 0);
    sync(&mut mq, 5, Some("s5-orig"), "s5-new").expect("sync5");
    assert_eq!(mq.batch_epoch(), 0);
    let enq_no_receipt = |mq: &mut MergeQueueState, actor: &str| {
        let mut entry = good_entry(5, "s5-new");
        entry.receipt = None;
        mq.apply_event(MqEvent::Enqueue {
            entry,
            requested_hotfix_by: Some(actor.into()),
        })
    };
    assert_eq!(
        enq_no_receipt(&mut mq, "rogue-pre-gate"),
        Err(MqEntryError::MissingReceipt(5))
    );
    assert!(mq.ordered_queue().is_empty() && mq.hotfix_denials().is_empty());
    enq(&mut mq, 5, "s5-new", None).expect("enq5");
    for other in ["s5-orig", "s5-unseen"] {
        assert_eq!(
            enq(&mut mq, 5, other, None),
            Err(MqEntryError::StaleHeadSha {
                pr: 5,
                submitted: other.into(),
                latest: "s5-new".into()
            })
        );
    }
    let ep_before_bad = mq.batch_epoch();
    let expected_receipt = mq.ordered_queue()[0].receipt.clone();
    assert_eq!(
        enq_no_receipt(&mut mq, "rogue-queued"),
        Err(MqEntryError::MissingReceipt(5))
    );
    assert_eq!(mq.batch_epoch(), ep_before_bad);
    assert_eq!(mq.ordered_queue()[0].receipt, expected_receipt);
    assert!(mq.hotfix_denials().is_empty());
    sync(&mut mq, 5, Some("s5-new"), "s5-new").expect("idemp-eq");
    sync(&mut mq, 5, None, "s5-new").expect("idemp-none");
    assert_eq!(mq.ordered_queue().len(), 1);
    assert_eq!(mq.batch_epoch(), ep_before_bad);

    // Exact redelivery / reversed revert (`s5-orig -> s5-new` while current is `s5-new`)
    // intentionally fails closed so a delayed `s5-new -> s5-orig` cannot roll state back
    assert_rec(sync(&mut mq, 5, Some("s5-orig"), "s5-new"), 5);
    assert!(mq.ordered_queue().is_empty());
    assert_eq!(mq.batch_epoch(), ep_before_bad + 1);
    assert_rec(sync(&mut mq, 5, Some("s5-new"), "s5-orig"), 5);
    assert_rec(enq(&mut mq, 5, "s5-orig", None), 5);
    reconcile(&mut mq, 5, "s5-new").expect("reconcile-a");
    enq(&mut mq, 5, "s5-new", None).expect("re-enq-a");

    // Lost/reordered forward webhook: queued at s5-new (A), A->B lost, B->C arrives -> fail closed
    let ep_before_lost = mq.batch_epoch();
    assert_rec(sync(&mut mq, 5, Some("s5-mid"), "s5-live-c"), 5);
    assert!(mq.ordered_queue().is_empty());
    assert_eq!(mq.batch_epoch(), ep_before_lost + 1);
    assert!(mq.reconcile_required().contains(&5));
    assert_rec(enq(&mut mq, 5, "s5-new", None), 5);
    assert_rec(enq(&mut mq, 5, "s5-live-c", None), 5);

    // Authoritative ReconcileHead to live C clears reconcile_required and pins current_head=C
    reconcile(&mut mq, 5, "s5-live-c").expect("reconcile-c");
    assert!(!mq.reconcile_required().contains(&5));
    assert_eq!(
        enq(&mut mq, 5, "s5-new", None),
        Err(MqEntryError::StaleHeadSha {
            pr: 5,
            submitted: "s5-new".into(),
            latest: "s5-live-c".into(),
        })
    );
    enq(&mut mq, 5, "s5-live-c", None).expect("enq-c");

    // Unknown-lineage Synchronize (None or blank before_sha) with a different head fails closed
    for unknown_before in [None, Some("   ")] {
        let ep_pre = mq.batch_epoch();
        assert_rec(sync(&mut mq, 5, unknown_before, "s5-unknown"), 5);
        assert!(mq.ordered_queue().is_empty());
        assert_eq!(mq.batch_epoch(), ep_pre + 1);
        reconcile(&mut mq, 5, "s5-live-c").expect("re-pin");
        enq(&mut mq, 5, "s5-live-c", None).expect("re-enq");
    }

    // Force-push ping-pong revert (B -> A) fails closed; late stale A -> B replay ALSO fails closed
    assert_rec(sync(&mut mq, 5, Some("s5-live-c"), "s5-new"), 5);
    assert!(mq.ordered_queue().is_empty());
    reconcile(&mut mq, 5, "s5-new").expect("reconcile-reverted");
    enq(&mut mq, 5, "s5-new", None).expect("enq-reverted");
    assert_rec(sync(&mut mq, 5, Some("s5-new"), "s5-live-c"), 5);
    reconcile(&mut mq, 5, "s5-new").expect("reconcile-post-replay");
    enq(&mut mq, 5, "s5-new", None).expect("enq-post-replay");

    // Divergent + blocked-period syncs record SHAs so post-ReconcileHead stale replays fail closed
    let mut cycle_mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).unwrap();
    enq(&mut cycle_mq, 9, "h-a", None).expect("a");
    assert_rec(sync(&mut cycle_mq, 9, Some("h-b"), "h-c"), 9);
    assert_rec(sync(&mut cycle_mq, 9, Some("h-x"), "h-y"), 9);
    reconcile(&mut cycle_mq, 9, "h-a").expect("confirm-a");
    for replay in ["h-b", "h-y"] {
        assert_rec(sync(&mut cycle_mq, 9, Some("h-a"), replay), 9);
        reconcile(&mut cycle_mq, 9, "h-a").expect("re-confirm-a");
    }
    reconcile(&mut cycle_mq, 9, "h-d").expect("d");
    sync(&mut cycle_mq, 9, Some("h-d"), "h-e").expect("d-e");
    sync(&mut cycle_mq, 9, Some("h-e"), "h-f").expect("e-f");
    assert_rec(sync(&mut cycle_mq, 9, Some("h-f"), "h-d"), 9);

    assert_eq!(
        sync(&mut mq, 999, None, "  "),
        Err(MqEntryError::EmptyHeadSha(999))
    );
    assert!(
        !mq.is_tracked(999)
            && !mq.seen_heads.contains_key(&999)
            && !mq.current_head.contains_key(&999)
    );
    let ep = mq.batch_epoch();
    assert_eq!(
        sync(&mut mq, 5, None, "  "),
        Err(MqEntryError::EmptyHeadSha(5))
    );
    assert!(mq.ordered_queue().is_empty() && mq.reconcile_required().contains(&5));
    assert_eq!(mq.batch_epoch(), ep + 1);
    reconcile(&mut mq, 5, "s5-new").expect("re-pin-after-blank");
    enq(&mut mq, 5, "s5-new", None).expect("re-enq-after-blank");
    assert_eq!(
        reconcile(&mut mq, 5, ""),
        Err(MqEntryError::EmptyHeadSha(5))
    );
    assert_eq!(
        reopen(&mut mq, 5, "s5-open"),
        Err(MqEntryError::PrNotClosed(5))
    );
    assert_eq!(mq.ordered_queue().len(), 1);
    let ep = mq.batch_epoch();
    for (sha, want_ep, want_base) in [
        ("  ", ep, "base0"),
        ("base1", ep + 1, "base1"),
        ("base1", ep + 1, "base1"),
    ] {
        mq.apply_event(MqEvent::BasePushed {
            new_base_sha: sha.into(),
        })
        .expect("base-push");
        assert_eq!((mq.batch_epoch(), mq.base_sha()), (want_ep, want_base));
    }
    mq.apply_event(MqEvent::Eject { pr_number: 5 })
        .expect("eject");
    assert!(mq.ordered_queue().is_empty());
    assert_eq!(mq.batch_epoch(), ep + 2);
    mq.apply_event(MqEvent::Eject { pr_number: 5 })
        .expect("eject-absent");
    assert_eq!(mq.batch_epoch(), ep + 2);
}

#[test]
fn pr_closed_clears_reconcile_required_tombstones_and_bounds_window() {
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).expect("mq");
    enq(&mut mq, 6, "s6-v1", None).expect("enq6");
    sync(&mut mq, 6, Some("s6-v1"), "s6-v2").expect("s6-v2");
    assert_rec(sync(&mut mq, 6, Some("wrong"), "s6-v3"), 6);
    assert_eq!(
        reopen(&mut mq, 6, "s6-v2"),
        Err(MqEntryError::PrNotClosed(6))
    );
    assert!(mq.reconcile_required().contains(&6));
    close_pr(&mut mq, 6);
    close_pr(&mut mq, 6);
    assert_eq!(mq.closed_prs.len(), 1);
    assert!(!mq.reconcile_required().contains(&6) && !mq.is_tracked(6));
    assert_eq!(
        enq(&mut mq, 6, "s6-v1", Some("rogue")),
        Err(MqEntryError::PrClosed(6))
    );
    assert!(mq.hotfix_denials().is_empty());
    let pre_close_seen = mq.seen_heads.get(&6).cloned();
    sync(&mut mq, 6, Some("s6-v1"), "s6-ignored").expect("sync-while-closed-ignored");
    assert!(!mq.current_head.contains_key(&6) && mq.seen_heads.get(&6) == pre_close_seen.as_ref());
    assert!(!mq.reconcile_required().contains(&6) && !mq.is_tracked(6));
    assert_eq!(
        reconcile(&mut mq, 6, "s6-stale"),
        Err(MqEntryError::PrClosed(6))
    );
    assert_eq!(reopen(&mut mq, 6, "  "), Err(MqEntryError::EmptyHeadSha(6)));
    assert!(mq.is_closed(6));
    reopen(&mut mq, 6, "s6-reopened").expect("reopen-pr");
    assert_rec(sync(&mut mq, 6, Some("s6-reopened"), "s6-v2"), 6);
    reconcile(&mut mq, 6, "s6-reopened").expect("re-pin-reopened");
    assert_eq!(
        enq(&mut mq, 6, "s6-v1", None),
        Err(MqEntryError::StaleHeadSha {
            pr: 6,
            submitted: "s6-v1".into(),
            latest: "s6-reopened".into(),
        })
    );
    enq(&mut mq, 6, "s6-reopened", None).expect("enq-reopened");
    let ep_before_close = mq.batch_epoch();
    close_pr(&mut mq, 6);
    assert_eq!(mq.batch_epoch(), ep_before_close + 1);
    assert!(mq.ordered_queue().is_empty());

    // Bounded FIFO closed_prs window (MAX_CLOSED_TOMBSTONES = 1024): evicts tombstone + seen_heads
    let mut closed_mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).unwrap();
    enq(&mut closed_mq, 1, "s1-hist", None).expect("seed-pr1");
    assert!(closed_mq.seen_heads.contains_key(&1));
    for pr in 1..=((MAX_CLOSED_TOMBSTONES as u64) + 3) {
        close_pr(&mut closed_mq, pr);
    }
    let last = (MAX_CLOSED_TOMBSTONES as u64) + 3;
    assert_eq!(closed_mq.closed_prs.len(), MAX_CLOSED_TOMBSTONES);
    assert_eq!(
        enq(&mut closed_mq, last, "s", None),
        Err(MqEntryError::PrClosed(last))
    );
    assert!(!closed_mq.is_closed(1) && !closed_mq.seen_heads.contains_key(&1));
}

#[test]
fn capacity_cap_fifo_bounds_seen_heads_lru_and_sequence_exhaustion() {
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
    assert_eq!(sync(&mut mq, over, None, "sha-over"), full);
    assert_eq!(reconcile(&mut mq, over, "sha-over"), full);

    enq(&mut mq, 1, "sha-1", Some("rogue-1")).expect("deny1");
    assert_eq!(
        sync(&mut mq, 1, Some("wrong"), "sha-1-v2"),
        Err(MqEntryError::ReconcileRequired(1))
    );
    mq.apply_event(MqEvent::PrClosed { pr_number: 1 })
        .expect("close1");
    assert!(!mq.reconcile_required().contains(&1));
    assert!(mq.hotfix_denials().contains(&(1, "rogue-1".to_owned())));
    assert_eq!(
        enq(&mut mq, 1, "sha-1", None),
        Err(MqEntryError::PrClosed(1))
    );
    enq(&mut mq, over, "sha-over", None).expect("fits-now");
    assert_eq!(
        reopen(&mut mq, 1, "sha-1-reopen"),
        Err(MqEntryError::QueueFull {
            pr: 1,
            max: MAX_TRACKED_PRS
        })
    );
    assert!(mq.is_closed(1));

    let mut denials_mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).unwrap();
    enq(&mut denials_mq, 1, "s1", Some("actor-0")).expect("d0");
    enq(&mut denials_mq, 1, "s1", Some(" ACTOR-0 ")).expect("d0-dup");
    assert_eq!(denials_mq.hotfix_denials().len(), 1);
    for i in 1..=(MAX_HOTFIX_DENIALS + 4) {
        enq(&mut denials_mq, 1, "s1", Some(&format!("actor-{i}"))).expect("d-fill");
    }
    assert_eq!(denials_mq.hotfix_denials().len(), MAX_HOTFIX_DENIALS);
    assert_eq!(denials_mq.hotfix_denials()[0], (1, "actor-5".to_owned()));

    // Bounded 64-SHA seen_heads LRU via apply_event: cap enforced, oldest evicted, LRU refresh
    // preserves revisited h-10 across 62 newer forward pushes (mutation-killing), and current_head
    // is never evicted even across 70 divergent syncs
    let mut push_mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).unwrap();
    enq(&mut push_mq, 7, "h-0", None).expect("h0");
    for step in 1..=70 {
        sync(
            &mut push_mq,
            7,
            Some(&format!("h-{}", step - 1)),
            &format!("h-{step}"),
        )
        .expect("push");
    }
    let seen = &push_mq.seen_heads[&7];
    assert_eq!(seen.len(), MAX_SEEN_HEADS_PER_PR);
    assert!(!seen.iter().any(|s| s == "h-0") && seen.last().map(String::as_str) == Some("h-70"));
    assert_eq!(
        sync(&mut push_mq, 7, Some("h-70"), "h-10"),
        Err(MqEntryError::ReconcileRequired(7))
    );
    reconcile(&mut push_mq, 7, "h-10").expect("refresh-h10");
    let mut prev = "h-10".to_owned();
    for step in 1..=62 {
        let next = format!("x-{step}");
        sync(&mut push_mq, 7, Some(&prev), &next).expect("fwd-after-refresh");
        prev = next;
    }
    assert_eq!(push_mq.seen_heads[&7].len(), MAX_SEEN_HEADS_PER_PR);
    assert_eq!(
        push_mq.current_head.get(&7).map(String::as_str),
        Some("x-62")
    );
    assert_rec(sync(&mut push_mq, 7, Some("x-62"), "h-10"), 7);
    assert_eq!(
        push_mq.current_head.get(&7).map(String::as_str),
        Some("x-62")
    );
    for i in 0..70 {
        assert_rec(
            sync(&mut push_mq, 7, Some(&format!("d-{i}")), &format!("e-{i}")),
            7,
        );
    }
    assert!(push_mq.seen_heads[&7].iter().any(|s| s == "x-62"));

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
