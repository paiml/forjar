use super::*;

fn rerun(red: &str, rerun: &str, rerun_verdict: PrefixVerdict) -> Option<FlakeConfirmation> {
    Some(FlakeConfirmation {
        red_batch_sha: red.into(),
        rerun_sha: rerun.into(),
        rerun_verdict,
    })
}

#[test]
fn seeded_violations_c14_to_c18_trip_repo_scoped_andon() {
    let results = run_mq_canary_suite();
    let ids: Vec<&str> = results.iter().map(|r| r.contract_id).collect();
    assert_eq!(ids, ["C-14", "C-15", "C-16", "C-16", "C-17", "C-18"]);
    for r in &results {
        assert!(r.tripped_andon, "{} failed to trip andon", r.contract_id);
        assert!(
            r.other_repo_unaffected,
            "{} leaked to sibling",
            r.contract_id
        );
    }
}

#[test]
fn c16_no_culprit_requeue_without_flake_confirmation_trips_andon() {
    for flake_confirmation in [
        None,
        rerun("sha1", "sha1", PrefixVerdict::Red),
        rerun("sha1", "sha1", PrefixVerdict::Inconclusive),
        rerun("sha1", "sha2", PrefixVerdict::Green),
        rerun(" ", " ", PrefixVerdict::Green),
    ] {
        let mut mon = MqContractMonitor::new();
        let ev = MqSpanEvent::BisectCompleted {
            repo: "r".into(),
            batch_prs: vec![1, 2],
            ejected_pr: None,
            requeued_prs: vec![1, 2],
            flake_confirmation,
        };
        let v = mon.observe(&ev).unwrap_or_else(|| panic!("passed: {ev:?}"));
        assert_eq!(v.contract_id, "C-16");
        assert!(v.detail.contains("without a green re-run"), "{v}");
        assert!(mon.is_repo_halted("r"));
    }
}

#[test]
fn clean_spans_seq0_flake_none_and_clear_preserves_evidence() {
    let mut mon = MqContractMonitor::new();
    let clean = [
        MqSpanEvent::MergePushed {
            repo: "paiml/forjar".into(),
            pr_number: 1,
            tested_sha: "sha1".into(),
            pushed_sha: "sha1".into(),
        },
        // First merge at seq 0 is valid in both Normal and Hotfix lanes
        MqSpanEvent::PrMerged {
            repo: "paiml/forjar".into(),
            pr_number: 1,
            priority_hotfix: false,
            enqueued_seq: 0,
        },
        MqSpanEvent::PrMerged {
            repo: "paiml/forjar".into(),
            pr_number: 99,
            priority_hotfix: true,
            enqueued_seq: 0,
        },
        MqSpanEvent::BisectCompleted {
            repo: "paiml/forjar".into(),
            batch_prs: vec![10, 20, 30],
            ejected_pr: Some(20),
            requeued_prs: vec![10, 30],
            flake_confirmation: None,
        },
        // Flake-confirmed full-batch requeue (ejected_pr: None)
        MqSpanEvent::BisectCompleted {
            repo: "paiml/forjar".into(),
            batch_prs: vec![10, 30],
            ejected_pr: None,
            requeued_prs: vec![10, 30],
            flake_confirmation: rerun("batch1", "batch1", PrefixVerdict::Green),
        },
        MqSpanEvent::BatchHeadCheck {
            repo: "paiml/forjar".into(),
            pr_number: 1,
            tested_head_sha: "sha1".into(),
            live_head_sha: "sha1".into(),
        },
    ];
    for ev in &clean {
        assert!(mon.observe(ev).is_none());
    }
    assert!(!mon.is_repo_halted("paiml/forjar"));

    let v = mon
        .observe(&MqSpanEvent::MergePushed {
            repo: "paiml/forjar".into(),
            pr_number: 2,
            tested_sha: "a".into(),
            pushed_sha: "b".into(),
        })
        .expect("violation");
    assert!(!v.to_string().is_empty());
    assert!(mon.is_repo_halted("paiml/forjar"));
    assert_eq!(
        mon.clear_andon("paiml/forjar", "", "fixed"),
        Err(AndonClearError::EmptyActor)
    );
    assert_eq!(
        mon.clear_andon("paiml/forjar", "noahgift", "   "),
        Err(AndonClearError::EmptyReason)
    );
    assert_eq!(
        mon.clear_andon("paiml/other", "noahgift", "fixed"),
        Err(AndonClearError::NotHalted("paiml/other".into()))
    );
    mon.clear_andon("paiml/forjar", "noahgift", "reverted bad push")
        .expect("clear");
    assert!(!mon.is_repo_halted("paiml/forjar"));
    assert_eq!(mon.clear_log().len(), 1);
    assert_eq!(mon.clear_log()[0].cleared_violations, vec![v]);
    for err in [
        AndonClearError::EmptyActor,
        AndonClearError::EmptyReason,
        AndonClearError::NotHalted("r".into()),
    ] {
        assert!(!err.to_string().is_empty());
    }
}

#[test]
fn edge_cases_empty_sha_hotfix_fifo_equal_seq_and_c16_guards() {
    let mut mon = MqContractMonitor::new();
    // Empty tested SHA fails C-14 and C-18 even when pushed/live is also empty
    assert_eq!(
        mon.observe(&MqSpanEvent::MergePushed {
            repo: "r1".into(),
            pr_number: 1,
            tested_sha: "  ".into(),
            pushed_sha: "  ".into(),
        })
        .expect("c14-empty")
        .contract_id,
        "C-14"
    );
    assert_eq!(
        mon.observe(&MqSpanEvent::BatchHeadCheck {
            repo: "r1".into(),
            pr_number: 1,
            tested_head_sha: "".into(),
            live_head_sha: "".into(),
        })
        .expect("c18-empty")
        .contract_id,
        "C-18"
    );
    // Hotfix lane FIFO inversion and equal-seq C-15 check
    assert!(mon
        .observe(&MqSpanEvent::PrMerged {
            repo: "r2".into(),
            pr_number: 1,
            priority_hotfix: true,
            enqueued_seq: 5,
        })
        .is_none());
    assert_eq!(
        mon.observe(&MqSpanEvent::PrMerged {
            repo: "r2".into(),
            pr_number: 2,
            priority_hotfix: true,
            enqueued_seq: 5,
        })
        .expect("c15-hotfix-eq")
        .contract_id,
        "C-15"
    );
    // C-17: the same PR merged twice is a duplicate, not a FIFO inversion
    assert_eq!(
        mon.observe(&MqSpanEvent::PrMerged {
            repo: "r2".into(),
            pr_number: 1,
            priority_hotfix: true,
            enqueued_seq: 6,
        })
        .expect("c17-dup")
        .contract_id,
        "C-17"
    );
    // C-16: empty batch, duplicate PRs, non-member culprit, and mismatched None requeue
    for bad in [
        MqSpanEvent::BisectCompleted {
            repo: "r3".into(),
            batch_prs: vec![],
            ejected_pr: None,
            requeued_prs: vec![],
            flake_confirmation: None,
        },
        MqSpanEvent::BisectCompleted {
            repo: "r3".into(),
            batch_prs: vec![1, 1],
            ejected_pr: Some(1),
            requeued_prs: vec![],
            flake_confirmation: None,
        },
        MqSpanEvent::BisectCompleted {
            repo: "r3".into(),
            batch_prs: vec![1, 2],
            ejected_pr: Some(99),
            requeued_prs: vec![1, 2],
            flake_confirmation: None,
        },
        MqSpanEvent::BisectCompleted {
            repo: "r3".into(),
            batch_prs: vec![1, 2],
            ejected_pr: None,
            requeued_prs: vec![1],
            flake_confirmation: rerun("batch1", "batch1", PrefixVerdict::Green),
        },
    ] {
        assert_eq!(mon.observe(&bad).expect("c16").contract_id, "C-16");
    }
}
