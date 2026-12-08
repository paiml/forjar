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
        assert_eq!(
            train.schedule_batch("base0", vec![(10, "s10".into())]),
            Err(SpeculationError::StaleHead {
                pr: 10,
                submitted: "s10".into(),
                live: "s10-v2".into(),
            })
        );
    }
}

#[test]
fn depth_four_cap_mid_chain_invalidation_and_post_complete_base_move() {
    let mut train = SpeculativeTrain::new(4, 1).expect("d4");
    let b1 = train
        .schedule_batch("base0", vec![(1, "s1".into())])
        .expect("b1");
    let b2 = train
        .schedule_batch("b1-sha", vec![(2, "s2".into())])
        .expect("b2");
    let b3 = train
        .schedule_batch("b2-sha", vec![(3, "s3".into())])
        .expect("b3");
    let b4 = train
        .schedule_batch("b3-sha", vec![(4, "s4".into())])
        .expect("b4");
    assert_eq!(
        train.schedule_batch("b4-sha", vec![(5, "s5".into())]),
        Err(SpeculationError::DepthCapReached { cap: 4 })
    );
    // Matching base_sha on front batch is NoOp (does NOT invalidate children)
    assert_eq!(train.on_base_moved("base0"), TrainAction::NoOp);
    train.set_phase(b1, BatchPhase::ReadyToPush).expect("r1");
    assert!(train.can_push(b1).expect("b1-ok"));

    // Completing b1 advances front to b2 (parent_sha == "b1-sha"); base push arriving at "b1-sha" is NoOp
    train.complete_batch(b1).expect("complete-b1");
    assert_eq!(train.on_base_moved("b1-sha"), TrainAction::NoOp);
    train.set_phase(b2, BatchPhase::ReadyToPush).expect("r2");
    assert!(train.can_push(b2).expect("b2-still-pushable"));

    // Mid-chain head move on PR 3 invalidates [b3, b4] while leaving front b2 pushable
    assert_eq!(
        train.on_head_moved(3, "s3-v2"),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![b3, b4]
        }
    );
    assert!(train.can_push(b2).expect("b2-still-ok"));

    // Late red check or set_phase on completed b1 is rejected and does not touch b2
    assert_eq!(
        train.on_batch_red(b1),
        Err(SpeculationError::BatchCompleted(b1))
    );
    assert_eq!(
        train.set_phase(b1, BatchPhase::Testing),
        Err(SpeculationError::BatchCompleted(b1))
    );

    // External base move invalidates front b2 + its new speculative child b5
    let b5 = train
        .schedule_batch("b2-sha", vec![(5, "s5".into())])
        .expect("b5");
    assert_eq!(
        train.on_base_moved("external-sha"),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![b2, b5]
        }
    );
}

#[test]
fn flake_retry_escalation_and_error_display_diagnostics() {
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

    let cases: [(SpeculationError, &str); 13] = [
        (SpeculationError::InvalidDepth(0), "speculation_depth 0"),
        (
            SpeculationError::DepthCapReached { cap: 2 },
            "depth cap (2)",
        ),
        (SpeculationError::EmptyBatch, "empty speculative batch"),
        (SpeculationError::BlankSha, "must be non-blank"),
        (SpeculationError::DuplicatePr(7), "PR #7"),
        (SpeculationError::PrAlreadyCompleted(8), "PR #8"),
        (
            SpeculationError::LiveHeadsCapReached {
                cap: MAX_LIVE_HEADS,
            },
            "live_heads capacity (1024)",
        ),
        (SpeculationError::BatchIdExhausted, "batch_id sequence"),
        (
            SpeculationError::StaleHead {
                pr: 9,
                submitted: "old".into(),
                live: "new".into(),
            },
            "PR #9 stale head 'old' != live 'new' (C-18)",
        ),
        (SpeculationError::BatchNotFound(11), "batch #11 not found"),
        (SpeculationError::BatchInvalidated(12), "batch #12"),
        (SpeculationError::BatchCompleted(13), "batch #13"),
        (SpeculationError::NotPushable(14), "batch #14"),
    ];
    for (err, expected) in cases {
        let msg = err.to_string();
        assert!(
            msg.contains(expected),
            "expected '{expected}' in Display output '{msg}'"
        );
    }
}

#[test]
fn unscheduled_webhooks_ignored_on_pr_closed_and_bounds_enforced() {
    let mut train = SpeculativeTrain::new(2, 0).expect("zero-retries");
    assert_eq!(train.on_base_moved("base0"), TrainAction::NoOp);
    assert_eq!(
        train.schedule_batch("  ", vec![(1, "s1".into())]),
        Err(SpeculationError::BlankSha)
    );
    assert_eq!(
        train.schedule_batch("base0", vec![(1, "".into())]),
        Err(SpeculationError::BlankSha)
    );

    // Unscheduled PR webhooks are ignored and NEVER populate live_heads (prevents DoS)
    for unrelated in 10_000..12_000u64 {
        assert_eq!(
            train.on_head_moved(unrelated, format!("sha-{unrelated}")),
            TrainAction::NoOp
        );
    }
    assert_eq!(train.live_heads_len(), 0);
    assert_eq!(train.on_head_moved(1, "   "), TrainAction::NoOp);
    assert_eq!(train.on_base_moved("   "), TrainAction::NoOp);

    // Active PR closed cascades invalidation and removes only the closed PR from live_heads
    let b1 = train
        .schedule_batch("base0", vec![(1, "s1".into()), (2, "s2".into())])
        .expect("b1");
    let b2 = train
        .schedule_batch("b1", vec![(3, "s3".into())])
        .expect("b2");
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
        train.on_pr_closed(1),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![b1, b2],
        }
    );
    assert_eq!(train.live_heads_len(), 2); // PR #2 and PR #3 retained; PR #1 retired
    assert_eq!(train.on_pr_closed(1), TrainAction::NoOp);

    // Zero flake retries escalates immediately; late ops on missing/invalidated fail cleanly
    let b3 = train
        .schedule_batch("base0", vec![(4, "s4".into())])
        .expect("b3");
    let b4 = train
        .schedule_batch("b3", vec![(5, "s5".into())])
        .expect("b4");
    assert_eq!(
        train.on_batch_red(b3),
        Ok(TrainAction::EscalateToBisect {
            batch_id: b3,
            invalidated_ids: vec![b3, b4],
        })
    );
    assert_eq!(
        train.on_batch_red(b3),
        Err(SpeculationError::BatchInvalidated(b3))
    );
    assert_eq!(
        train.complete_batch(b3),
        Err(SpeculationError::NotPushable(b3))
    );
    for missing in [999u64] {
        assert_eq!(
            train.complete_batch(missing),
            Err(SpeculationError::BatchNotFound(missing))
        );
        assert_eq!(
            train.set_phase(missing, BatchPhase::Testing),
            Err(SpeculationError::BatchNotFound(missing))
        );
        assert_eq!(
            train.on_batch_red(missing),
            Err(SpeculationError::BatchNotFound(missing))
        );
    }

    // Rescheduling a completed PR is rejected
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
}

#[test]
fn non_front_post_retry_history_eviction_and_live_heads_cap_enforced() {
    // Head-moved on non-front Formed/Testing batches leaves front pushable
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

    // Head-moved during post-RetryFlake Testing phase cascades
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

    // History eviction clears completed PR live_heads while preserving open invalidated PR heads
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
    assert_eq!(
        hist.schedule_batch("base", vec![(1, "s1-old".into())]),
        Err(SpeculationError::StaleHead {
            pr: 1,
            submitted: "s1-old".into(),
            live: "s1-new".into(),
        })
    );
    assert_eq!(hist.live_heads_len(), MAX_RETAINED_BATCHES + 1);

    // MAX_LIVE_HEADS fail-closed cap + recovery via on_pr_closed, and BatchIdExhausted check
    let mut bounded = SpeculativeTrain::new(1, 0).expect("bounded");
    let batch_prs: Vec<(u64, String)> = (1..=(MAX_LIVE_HEADS as u64))
        .map(|i| (i, format!("sha-{i}")))
        .collect();
    let full_id = bounded.schedule_batch("base", batch_prs).expect("full");
    assert_eq!(
        bounded.on_head_moved(1, "sha-1-v2"),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![full_id],
        }
    );
    let over_pr = (MAX_LIVE_HEADS as u64) + 1;
    assert_eq!(
        bounded.schedule_batch("base", vec![(over_pr, "s".into())]),
        Err(SpeculationError::LiveHeadsCapReached {
            cap: MAX_LIVE_HEADS,
        })
    );
    assert_eq!(bounded.on_pr_closed(2), TrainAction::NoOp);
    assert!(bounded
        .schedule_batch("base", vec![(over_pr, "s".into())])
        .is_ok());

    let mut exhausted = SpeculativeTrain::new(1, 0).expect("exh");
    exhausted.next_id = u64::MAX;
    assert_eq!(
        exhausted.schedule_batch("base", vec![(1, "s1".into())]),
        Err(SpeculationError::BatchIdExhausted)
    );
    assert_eq!(exhausted.live_heads_len(), 0);
}
