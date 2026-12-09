use super::*;

fn sched(t: &mut SpeculativeTrain, b: &str, pr: u64, sha: &str) -> Result<u64, SpeculationError> {
    t.schedule_batch(b, vec![(pr, sha.into())])
}

#[test]
fn c18_head_moved_at_every_phase_cascades_and_rejects_stale_reschedule() {
    for phase in [
        BatchPhase::Formed,
        BatchPhase::Testing,
        BatchPhase::ReadyToPush,
    ] {
        let mut train = SpeculativeTrain::new(2, 1).expect("train");
        let b1 = sched(&mut train, "base0", 10, "s10").expect("b1");
        let b2 = sched(&mut train, "b1-sha", 20, "s20").expect("b2");
        assert_eq!(
            sched(&mut train, "b2-sha", 30, "s30"),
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
        // Late red check on C-18-invalidated batch (even with retry budget left) MUST reject
        assert_eq!(
            train.on_batch_red(b1),
            Err(SpeculationError::BatchInvalidated(b1))
        );
        // PR 10 moved -> pinned in live_heads; PR 20 did not move -> released immediately
        assert_eq!(train.live_heads_len(), 1);
        assert_eq!(
            train.schedule_batch("base0", vec![(10, "s10".into())]),
            Err(SpeculationError::StaleHead {
                pr: 10,
                submitted: "s10".into(),
                live: "s10-v2".into(),
            })
        );
        // Second head move on pinned inactive PR #10 returns NoOp and advances the pinned SHA
        assert_eq!(train.on_head_moved(10, "s10-v3"), TrainAction::NoOp);
        assert_eq!(
            train.schedule_batch("base0", vec![(10, "s10-v2".into())]),
            Err(SpeculationError::StaleHead {
                pr: 10,
                submitted: "s10-v2".into(),
                live: "s10-v3".into(),
            })
        );
        assert!(train
            .schedule_batch("base0", vec![(10, "s10-v3".into())])
            .is_ok());
    }
}

#[test]
fn depth_four_cap_post_complete_base_move_and_reversed_event_order() {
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
    assert_eq!(train.on_base_moved("base0"), TrainAction::NoOp);
    train.set_phase(b1, BatchPhase::ReadyToPush).expect("r1");
    assert!(train.can_push(b1).expect("b1-ok"));

    // Completing b1 releases PR #1 from live_heads immediately and advances front to b2;
    // exact fast-forward base push arriving at "b1-sha" is NoOp
    train.complete_batch(b1).expect("complete-b1");
    assert_eq!(train.live_heads_len(), 3);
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
    assert_eq!(
        train.on_batch_red(b1),
        Err(SpeculationError::BatchCompleted(b1))
    );
    assert_eq!(
        train.set_phase(b1, BatchPhase::Testing),
        Err(SpeculationError::BatchCompleted(b1))
    );

    // External or delayed base push (e.g. stale replay of "base0" after b1 completed)
    // invalidates front b2 + child b5 fail-closed
    let b5 = train
        .schedule_batch("b2-sha", vec![(5, "s5".into())])
        .expect("b5");
    assert_eq!(
        train.on_base_moved("base0"),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![b2, b5]
        }
    );

    // Reversed event order: if push or close webhook arrives BEFORE complete_batch,
    // the front ReadyToPush batch + children are invalidated and complete_batch rejects
    let mut rev_base = SpeculativeTrain::new(2, 0).expect("rb");
    let rb1 = rev_base
        .schedule_batch("base0", vec![(1, "s1".into())])
        .expect("rb1");
    let rb2 = rev_base
        .schedule_batch("rb1-sha", vec![(2, "s2".into())])
        .expect("rb2");
    rev_base.set_phase(rb1, BatchPhase::ReadyToPush).expect("r");
    assert_eq!(
        rev_base.on_base_moved("rb1-sha"),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![rb1, rb2],
        }
    );
    assert_eq!(
        rev_base.complete_batch(rb1),
        Err(SpeculationError::NotPushable(rb1))
    );

    let mut rev_close = SpeculativeTrain::new(2, 0).expect("rc");
    let rc1 = rev_close
        .schedule_batch("base0", vec![(1, "s1".into())])
        .expect("rc1");
    let rc2 = rev_close
        .schedule_batch("rc1-sha", vec![(2, "s2".into())])
        .expect("rc2");
    rev_close
        .set_phase(rc1, BatchPhase::ReadyToPush)
        .expect("r");
    assert_eq!(
        rev_close.on_pr_closed(1),
        TrainAction::InvalidatedBatches {
            batch_ids: vec![rc1, rc2],
        }
    );
    assert_eq!(
        rev_close.complete_batch(rc1),
        Err(SpeculationError::NotPushable(rc1))
    );
}

#[test]
fn flake_retry_escalation_and_exact_error_display_messages() {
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
    assert_eq!(
        train.on_batch_red(b1),
        Ok(TrainAction::EscalateToBisect {
            batch_id: b1,
            invalidated_ids: vec![b1, b2]
        })
    );
    // Escalation releases unmoved PRs from live_heads immediately
    assert_eq!(train.live_heads_len(), 0);

    for i in 10..14u64 {
        let id = train
            .schedule_batch("b0", vec![(i, format!("s{i}"))])
            .expect("sched");
        train.set_phase(id, BatchPhase::ReadyToPush).expect("rdy");
        train.complete_batch(id).expect("complete");
    }
    assert_eq!(train.live_heads_len(), 0);
    assert_eq!(
        train.can_push(999),
        Err(SpeculationError::BatchNotFound(999))
    );

    let cases: [(SpeculationError, &str); 13] = [
        (
            SpeculationError::InvalidDepth(0),
            "speculation_depth 0 must be in 1..=4",
        ),
        (
            SpeculationError::DepthCapReached { cap: 2 },
            "speculation depth cap (2) reached",
        ),
        (
            SpeculationError::EmptyBatch,
            "cannot schedule empty speculative batch",
        ),
        (
            SpeculationError::BlankSha,
            "parent_sha and PR head SHAs must be non-blank",
        ),
        (
            SpeculationError::DuplicatePr(7),
            "duplicate or already-active PR #7",
        ),
        (
            SpeculationError::PrAlreadyCompleted(8),
            "PR #8 already completed in a retained batch",
        ),
        (
            SpeculationError::LiveHeadsCapReached {
                cap: MAX_LIVE_HEADS,
            },
            "live_heads capacity (1024) reached; retire closed PRs",
        ),
        (
            SpeculationError::BatchIdExhausted,
            "speculative batch_id sequence exhausted",
        ),
        (
            SpeculationError::StaleHead {
                pr: 9,
                submitted: "old".into(),
                live: "new".into(),
            },
            "PR #9 stale head 'old' != live 'new' (C-18)",
        ),
        (
            SpeculationError::BatchNotFound(11),
            "speculative batch #11 not found",
        ),
        (
            SpeculationError::BatchInvalidated(12),
            "speculative batch #12 was invalidated (C-18)",
        ),
        (
            SpeculationError::BatchCompleted(13),
            "speculative batch #13 already completed",
        ),
        (
            SpeculationError::NotPushable(14),
            "speculative batch #14 is not the front ReadyToPush batch",
        ),
    ];
    for (err, expected) in cases {
        assert_eq!(err.to_string(), expected);
    }
}

#[test]
fn unscheduled_webhooks_base_move_capacity_and_can_push_live_head_guard() {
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

    for unrelated in 10_000..12_000u64 {
        assert_eq!(
            train.on_head_moved(unrelated, format!("sha-{unrelated}")),
            TrainAction::NoOp
        );
    }
    assert_eq!(train.live_heads_len(), 0);
    assert_eq!(train.on_head_moved(1, "   "), TrainAction::NoOp);
    assert_eq!(train.on_base_moved("   "), TrainAction::NoOp);

    // Base-move and bisect invalidations > MAX_LIVE_HEADS NEVER leak live_heads capacity
    for i in 1..=((MAX_LIVE_HEADS as u64) + 100) {
        let id = train
            .schedule_batch(format!("base-{i}"), vec![(i, format!("s{i}"))])
            .expect("sched-no-leak");
        if i % 2 == 0 {
            assert_eq!(
                train.on_base_moved(&format!("ext-{i}")),
                TrainAction::InvalidatedBatches {
                    batch_ids: vec![id],
                }
            );
        } else {
            assert_eq!(
                train.on_batch_red(id),
                Ok(TrainAction::EscalateToBisect {
                    batch_id: id,
                    invalidated_ids: vec![id],
                })
            );
        }
    }
    assert_eq!(train.live_heads_len(), 0);

    let missing = 999_999u64;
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

    // Defensive C-18 check in can_push fails closed if live_heads diverges from active batch
    let mut def = SpeculativeTrain::new(1, 0).expect("def");
    let d1 = def
        .schedule_batch("base0", vec![(7, "s7".into())])
        .expect("d1");
    def.set_phase(d1, BatchPhase::ReadyToPush).expect("rdy");
    assert!(def.can_push(d1).expect("match"));
    def.live_heads.insert(7, "s7-diverged".into());
    assert!(!def.can_push(d1).expect("diverged-must-block"));
}

#[test]
fn retention_window_eviction_live_heads_cap_and_batch_id_exhaustion() {
    // Non-front Formed/Testing and post-RetryFlake head-moved cascade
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

    // History eviction: head-moved PR #1 stays pinned after eviction; completed PR #2 is rejected
    // while within MAX_RETAINED_BATCHES and becomes schedulable again after FIFO eviction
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
    let c2 = hist
        .schedule_batch("base", vec![(2, "s2".into())])
        .expect("c2");
    hist.set_phase(c2, BatchPhase::ReadyToPush).expect("r2");
    hist.complete_batch(c2).expect("done2");
    assert_eq!(
        hist.schedule_batch("base", vec![(2, "s2".into())]),
        Err(SpeculationError::PrAlreadyCompleted(2))
    );
    for i in 3..=((MAX_RETAINED_BATCHES as u64) + 6) {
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
    // PR #1's head-moved entry survived eviction; completed batches freed live_heads immediately
    assert_eq!(hist.live_heads_len(), 1);
    assert_eq!(
        hist.schedule_batch("base", vec![(1, "s1-old".into())]),
        Err(SpeculationError::StaleHead {
            pr: 1,
            submitted: "s1-old".into(),
            live: "s1-new".into(),
        })
    );
    // PR #2 was evicted past MAX_RETAINED_BATCHES so its window expired
    assert!(hist.schedule_batch("base", vec![(2, "s2".into())]).is_ok());

    // MAX_LIVE_HEADS fail-closed cap when 1024 PRs have pinned head-moves + BatchIdExhausted
    let mut bounded = SpeculativeTrain::new(1, 0).expect("bounded");
    for i in 1..=(MAX_LIVE_HEADS as u64) {
        bounded
            .schedule_batch("base", vec![(i, format!("sha-{i}"))])
            .expect("sched");
        bounded.on_head_moved(i, format!("sha-{i}-v2"));
    }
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

    // Whitespace-padded SHAs fail closed across schedule_batch, on_head_moved, and on_base_moved
    let mut t = SpeculativeTrain::new(2, 0).expect("t");
    let b1 = sched(&mut t, "base", 1, "s1").expect("b1");
    t.set_phase(b1, BatchPhase::ReadyToPush).expect("rdy");
    for bad in [" base ", "base ", " base"] {
        assert_eq!(sched(&mut t, bad, 2, "s2"), Err(SpeculationError::BlankSha));
        assert_eq!(
            sched(&mut t, "base", 2, bad),
            Err(SpeculationError::BlankSha)
        );
        assert_eq!(t.on_head_moved(1, bad), TrainAction::NoOp);
        assert_eq!(t.on_base_moved(bad), TrainAction::NoOp);
        assert_eq!(t.can_push(b1), Ok(true));
    }
}
