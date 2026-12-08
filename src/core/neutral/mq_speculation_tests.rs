use super::*;

#[test]
fn c18_head_moved_at_every_phase_cascades_and_rejects_stale_reschedule() {
    for phase in [
        BatchPhase::Formed,
        BatchPhase::Testing,
        BatchPhase::ReadyToPush,
    ] {
        let mut train = SpeculativeTrain::new(2, 1).expect("train");
        let b1 = train
            .schedule_batch("base0", vec![(10, "s10".into())])
            .expect("b1");
        let b2 = train
            .schedule_batch("b1-sha", vec![(20, "s20".into())])
            .expect("b2");
        assert_eq!(
            train.schedule_batch("b2-sha", vec![(30, "s30".into())]),
            Err(SpeculationError::DepthCapReached { cap: 2 })
        );
        assert!(!train.can_push(b1).expect("formed"));
        train.set_phase(b2, BatchPhase::ReadyToPush).expect("p2");
        assert!(!train.can_push(b2).expect("behind-b1"));
        train.set_phase(b1, phase).expect("p1");
        assert_eq!(
            train.can_push(b1).expect("p1-chk"),
            phase == BatchPhase::ReadyToPush
        );

        assert_eq!(train.on_head_moved(10, "s10"), TrainAction::NoOp);
        assert_eq!(
            train.on_head_moved(10, "s10-v2"),
            TrainAction::InvalidatedBatches {
                batch_ids: vec![b1, b2]
            }
        );
        assert!(!train.can_push(b1).expect("p1-inv"));
        assert!(!train.can_push(b2).expect("p2-inv"));
        assert_eq!(
            train.set_phase(b1, BatchPhase::Testing),
            Err(SpeculationError::BatchInvalidated(b1))
        );
        assert!(matches!(
            train.schedule_batch("base0", vec![(10, "s10".into())]),
            Err(SpeculationError::StaleHead { pr: 10, .. })
        ));
    }
}

#[test]
fn depth_four_cap_mid_chain_invalidation_and_base_move_front_only() {
    let mut train = SpeculativeTrain::new(4, 1).expect("d4");
    let b1 = train
        .schedule_batch("base0", vec![(1, "s1".into())])
        .expect("b1");
    let b2 = train
        .schedule_batch("b1", vec![(2, "s2".into())])
        .expect("b2");
    let b3 = train
        .schedule_batch("b2", vec![(3, "s3".into())])
        .expect("b3");
    let b4 = train
        .schedule_batch("b3", vec![(4, "s4".into())])
        .expect("b4");
    assert_eq!(
        train.schedule_batch("b4", vec![(5, "s5".into())]),
        Err(SpeculationError::DepthCapReached { cap: 4 })
    );
    // Redelivered/matching base_sha on front batch is NoOp (does NOT invalidate children)
    assert_eq!(train.on_base_moved("base0"), TrainAction::NoOp);
    train.set_phase(b1, BatchPhase::ReadyToPush).expect("r1");
    assert!(train.can_push(b1).expect("b1-ok"));

    // Mid-chain head move on PR 2 invalidates [b2, b3, b4] while leaving b1 pushable
    assert_eq!(
        train.on_head_moved(2, "s2-v2"),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![b2, b3, b4]
        }
    );
    assert!(train.can_push(b1).expect("b1-still-ok"));
    train.complete_batch(b1).expect("complete-b1");

    // Late red check or set_phase on completed b1 is rejected and does not touch b5
    let b5 = train
        .schedule_batch("b1", vec![(5, "s5".into())])
        .expect("b5");
    assert_eq!(
        train.on_batch_red(b1),
        Err(SpeculationError::BatchCompleted(b1))
    );
    assert_eq!(
        train.set_phase(b1, BatchPhase::Testing),
        Err(SpeculationError::BatchCompleted(b1))
    );
    train.set_phase(b5, BatchPhase::ReadyToPush).expect("r5");
    assert!(train.can_push(b5).expect("b5-ok"));

    // External base move invalidates front b5 + its speculative child b6
    let b6 = train
        .schedule_batch("b5", vec![(6, "s6".into())])
        .expect("b6");
    assert_eq!(
        train.on_base_moved("external-sha"),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![b5, b6]
        }
    );
}

#[test]
fn flake_retry_resets_phase_escalates_and_validates_errors() {
    assert_eq!(
        SpeculativeTrain::new(0, 1).unwrap_err(),
        SpeculationError::InvalidDepth(0)
    );
    assert_eq!(
        SpeculativeTrain::new(5, 1).unwrap_err(),
        SpeculationError::InvalidDepth(5)
    );
    let mut train = SpeculativeTrain::new(2, 1).expect("train");
    assert_eq!(
        train.schedule_batch("b0", vec![]),
        Err(SpeculationError::EmptyBatch)
    );
    assert_eq!(
        train.schedule_batch("b0", vec![(1, "a".into()), (1, "b".into())]),
        Err(SpeculationError::DuplicatePr(1))
    );
    let b1 = train
        .schedule_batch("b0", vec![(1, "s1".into())])
        .expect("b1");
    assert_eq!(
        train.schedule_batch("b1", vec![(1, "s1".into())]),
        Err(SpeculationError::DuplicatePr(1))
    );
    let b2 = train
        .schedule_batch("b1", vec![(2, "s2".into())])
        .expect("b2");
    // RetryFlake resets ReadyToPush back to Testing so can_push becomes false
    train.set_phase(b1, BatchPhase::ReadyToPush).expect("r1");
    assert!(train.can_push(b1).expect("can"));
    assert_eq!(
        train.on_batch_red(b1),
        Ok(TrainAction::RetryFlake {
            batch_id: b1,
            attempt: 1
        })
    );
    assert!(!train.can_push(b1).expect("reset-to-testing"));
    // Second red escalates and cascades to b2
    assert_eq!(
        train.on_batch_red(b1),
        Ok(TrainAction::EscalateToBisect {
            batch_id: b1,
            invalidated_ids: vec![b1, b2]
        })
    );
    // > depth_cap sequential completions succeed via complete_batch
    for i in 10..14u64 {
        let id = train
            .schedule_batch("b0", vec![(i, format!("s{i}"))])
            .expect("sched");
        train.set_phase(id, BatchPhase::ReadyToPush).expect("rdy");
        train.complete_batch(id).expect("complete");
    }
    assert_eq!(
        train.can_push(999),
        Err(SpeculationError::BatchNotFound(999))
    );
    for err in [
        SpeculationError::InvalidDepth(0),
        SpeculationError::DepthCapReached { cap: 2 },
        SpeculationError::EmptyBatch,
        SpeculationError::BlankSha,
        SpeculationError::DuplicatePr(1),
        SpeculationError::PrAlreadyCompleted(1),
        SpeculationError::LiveHeadsCapReached {
            cap: MAX_LIVE_HEADS,
        },
        SpeculationError::StaleHead {
            pr: 1,
            submitted: "a".into(),
            live: "b".into(),
        },
        SpeculationError::BatchNotFound(1),
        SpeculationError::BatchInvalidated(1),
        SpeculationError::BatchCompleted(1),
        SpeculationError::NotPushable(1),
    ] {
        assert!(!err.to_string().is_empty());
    }
}

#[test]
fn blank_shas_zero_flake_retries_not_pushable_and_pruning_are_enforced() {
    let mut train = SpeculativeTrain::new(2, 0).expect("zero-retries");
    // Empty train base move is NoOp
    assert_eq!(train.on_base_moved("base0"), TrainAction::NoOp);
    // Blank parent or PR head SHA is rejected
    assert_eq!(
        train.schedule_batch("  ", vec![(1, "s1".into())]),
        Err(SpeculationError::BlankSha)
    );
    assert_eq!(
        train.schedule_batch("base0", vec![(1, "".into())]),
        Err(SpeculationError::BlankSha)
    );
    // Unqueued head move returns NoOp and pins live_heads so stale schedule fails
    assert_eq!(train.on_head_moved(50, "s50-live"), TrainAction::NoOp);
    assert_eq!(train.on_head_moved(50, "   "), TrainAction::NoOp);
    assert_eq!(
        train.schedule_batch("base0", vec![(50, "s50-old".into())]),
        Err(SpeculationError::StaleHead {
            pr: 50,
            submitted: "s50-old".into(),
            live: "s50-live".into(),
        })
    );
    assert!(train.prune_pr(50));
    assert!(!train.prune_pr(50));

    let b1 = train
        .schedule_batch("base0", vec![(1, "s1".into())])
        .expect("b1");
    let b2 = train
        .schedule_batch("b1", vec![(2, "s2".into())])
        .expect("b2");
    // Active PR cannot be pruned; blank base move does not invalidate
    assert!(!train.prune_pr(1));
    assert_eq!(train.on_base_moved("  "), TrainAction::NoOp);
    // NotPushable for Formed front batch and behind-front ReadyToPush batch
    assert_eq!(
        train.complete_batch(b1),
        Err(SpeculationError::NotPushable(b1))
    );
    train.set_phase(b2, BatchPhase::ReadyToPush).expect("r2");
    assert_eq!(
        train.complete_batch(b2),
        Err(SpeculationError::NotPushable(b2))
    );
    assert_eq!(
        train.complete_batch(999),
        Err(SpeculationError::BatchNotFound(999))
    );
    assert_eq!(
        train.set_phase(999, BatchPhase::Testing),
        Err(SpeculationError::BatchNotFound(999))
    );
    assert_eq!(
        train.on_batch_red(999),
        Err(SpeculationError::BatchNotFound(999))
    );
    // max_flake_retries == 0 escalates immediately on first red (kills < vs <=)
    assert_eq!(
        train.on_batch_red(b1),
        Ok(TrainAction::EscalateToBisect {
            batch_id: b1,
            invalidated_ids: vec![b1, b2],
        })
    );
    assert_eq!(
        train.on_batch_red(b1),
        Err(SpeculationError::BatchInvalidated(b1))
    );
    assert_eq!(
        train.complete_batch(b1),
        Err(SpeculationError::NotPushable(b1))
    );
    // Inactive PR can be pruned after invalidation
    assert!(train.prune_pr(1));

    // Rescheduling a completed PR is rejected (PrAlreadyCompleted)
    let mut completed_chk = SpeculativeTrain::new(2, 0).expect("chk");
    let c1 = completed_chk
        .schedule_batch("base0", vec![(42, "s42".into())])
        .expect("c1");
    completed_chk
        .set_phase(c1, BatchPhase::ReadyToPush)
        .expect("c1-rdy");
    completed_chk.complete_batch(c1).expect("c1-done");
    assert_eq!(
        completed_chk.schedule_batch("c1", vec![(42, "s42".into())]),
        Err(SpeculationError::PrAlreadyCompleted(42))
    );

    // Head-moved during post-RetryFlake Testing phase and on non-front Formed/Testing batches
    for non_front_phase in [BatchPhase::Formed, BatchPhase::Testing] {
        let mut nf = SpeculativeTrain::new(3, 1).expect("nf");
        let f1 = nf.schedule_batch("b0", vec![(1, "s1".into())]).expect("f1");
        let f2 = nf.schedule_batch("f1", vec![(2, "s2".into())]).expect("f2");
        let f3 = nf.schedule_batch("f2", vec![(3, "s3".into())]).expect("f3");
        nf.set_phase(f1, BatchPhase::ReadyToPush).expect("r1");
        nf.set_phase(f2, non_front_phase).expect("p2");
        assert_eq!(
            nf.on_head_moved(2, "s2-v2"),
            TrainAction::InvalidatedBatches {
                batch_ids: vec![f2, f3],
            }
        );
        assert!(nf.can_push(f1).expect("f1-ok"));
    }
    let mut rf = SpeculativeTrain::new(2, 1).expect("rf");
    let r1 = rf.schedule_batch("b0", vec![(1, "s1".into())]).expect("r1");
    let r2 = rf.schedule_batch("r1", vec![(2, "s2".into())]).expect("r2");
    rf.set_phase(r1, BatchPhase::ReadyToPush).expect("r1-rdy");
    assert_eq!(
        rf.on_batch_red(r1),
        Ok(TrainAction::RetryFlake {
            batch_id: r1,
            attempt: 1,
        })
    );
    assert_eq!(
        rf.on_head_moved(1, "s1-after-retry"),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![r1, r2],
        }
    );

    // History pruning bounds retained batches, frees completed live_heads, AND preserves
    // invalidated open PR live_heads so C-18 stale-SHA rejection survives history eviction
    let mut hist = SpeculativeTrain::new(1, 0).expect("hist");
    let inv = hist
        .schedule_batch("base", vec![(1, "s1-old".into())])
        .expect("inv");
    assert_eq!(
        hist.on_head_moved(1, "s1-new"),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![inv],
        }
    );
    for i in 2..=((MAX_RETAINED_BATCHES as u64) + 6) {
        let id = hist
            .schedule_batch("base", vec![(i, format!("s{i}"))])
            .expect("sched-hist");
        hist.set_phase(id, BatchPhase::ReadyToPush).expect("rdy");
        hist.complete_batch(id).expect("done");
    }
    assert_eq!(
        hist.can_push(inv),
        Err(SpeculationError::BatchNotFound(inv))
    );
    // PR #1's invalidated batch was evicted, yet its newer live head survived -> s1-old rejected
    assert_eq!(
        hist.schedule_batch("base", vec![(1, "s1-old".into())]),
        Err(SpeculationError::StaleHead {
            pr: 1,
            submitted: "s1-old".into(),
            live: "s1-new".into(),
        })
    );
    // Completed batches' evicted PRs were cleared: retained completed (256) + open PR #1 = 257
    assert_eq!(hist.live_heads_len(), MAX_RETAINED_BATCHES + 1);

    // live_heads is bounded at MAX_LIVE_HEADS: active tracked PRs STILL invalidate when full,
    // while untracked PRs return explicit LiveHeadsCapacityExceeded (never silent NoOp)
    let mut bounded = SpeculativeTrain::new(1, 0).expect("bounded");
    let active_id = bounded
        .schedule_batch("base", vec![(1, "sha-1".into())])
        .expect("active-1");
    bounded
        .set_phase(active_id, BatchPhase::ReadyToPush)
        .expect("rdy-1");
    for i in 2..=(MAX_LIVE_HEADS as u64) {
        assert_eq!(
            bounded.on_head_moved(i, format!("sha-{i}")),
            TrainAction::NoOp
        );
    }
    assert_eq!(bounded.live_heads_len(), MAX_LIVE_HEADS);
    // Untracked PR beyond cap signals LiveHeadsCapacityExceeded (not silent NoOp)
    let over_pr = (MAX_LIVE_HEADS as u64) + 1;
    assert_eq!(
        bounded.on_head_moved(over_pr, "sha-over"),
        TrainAction::LiveHeadsCapacityExceeded {
            pr_number: over_pr,
            cap: MAX_LIVE_HEADS,
        }
    );
    assert_eq!(
        bounded.schedule_batch("base", vec![(over_pr, "s".into())]),
        Err(SpeculationError::DepthCapReached { cap: 1 })
    );
    // Moving the head of ALREADY-TRACKED active PR #1 while map is full MUST still invalidate!
    assert_eq!(
        bounded.on_head_moved(1, "sha-1-v2"),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![active_id],
        }
    );
    assert!(!bounded.can_push(active_id).expect("inv-active"));
    assert_eq!(
        bounded.schedule_batch("base", vec![(over_pr, "s".into())]),
        Err(SpeculationError::LiveHeadsCapReached {
            cap: MAX_LIVE_HEADS,
        })
    );
    assert!(bounded.prune_pr(2));
    assert!(bounded
        .schedule_batch("base", vec![(over_pr, "s".into())])
        .is_ok());
}
