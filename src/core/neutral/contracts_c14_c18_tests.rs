use super::*;
use crate::core::neutral::mq_state_types::QuorumReceipt;

fn good_entry(pr: u64, sha: &str) -> MqEntry {
    MqEntry {
        pr_number: pr,
        head_sha: sha.into(),
        priority: MqPriority::Normal,
        enqueued_seq: pr,
        pmat_ticket: Some("PMAT-1834".into()),
        receipt: Some(QuorumReceipt {
            reviewed_sha: sha.into(),
            lane_models: vec!["haiku".into(), "sonnet".into(), "opus".into()],
            author_model: "gemini-4-neon-high".into(),
            waived: false,
        }),
    }
}

#[test]
fn contract_ids_display_and_forjar_error_conversion() {
    let names: Vec<String> = MqContractId::ALL.iter().map(ToString::to_string).collect();
    assert_eq!(names, vec!["C-14", "C-15", "C-16", "C-17", "C-18", "C-25"]);
    let v = MqContractViolation {
        id: MqContractId::C14,
        detail: "mismatch".into(),
    };
    let fe: ForjarError = v.into();
    assert_eq!(fe.message(), "contract C-14 violated: mismatch");
}

#[test]
fn c14_and_c15_pass_valid_traces_and_reject_violations() {
    let good_c14 = vec![MergeSpan {
        repo: "paiml/forjar".into(),
        tested_sha: "abc123".into(),
        new_base_sha: "abc123".into(),
        all_required_checks_green: true,
    }];
    assert!(check_c14_tested_sha(&good_c14).is_ok());
    assert_eq!(check_c14_tested_sha(&[]).unwrap_err().id, MqContractId::C14);

    let mut bad_sha = good_c14.clone();
    bad_sha[0].new_base_sha = "untested".into();
    assert_eq!(
        check_c14_tested_sha(&bad_sha).unwrap_err().id,
        MqContractId::C14
    );

    // Blank BOTH SHAs equally (only the blank check catches this) and mirror blank new_base_sha
    for (tested, base) in [("  ", "  "), ("abc123", "  "), ("  ", "abc123")] {
        let mut bad_blank = good_c14.clone();
        bad_blank[0].tested_sha = tested.into();
        bad_blank[0].new_base_sha = base.into();
        assert_eq!(
            check_c14_tested_sha(&bad_blank).unwrap_err().id,
            MqContractId::C14
        );
    }

    let mut bad_red = good_c14;
    bad_red[0].all_required_checks_green = false;
    assert_eq!(
        check_c14_tested_sha(&bad_red).unwrap_err().id,
        MqContractId::C14
    );

    // C-15: empty trace fails closed; Hotfix and Normal sequences are independent per repo
    assert_eq!(
        check_c15_fifo_within_priority(&[]).unwrap_err().id,
        MqContractId::C15
    );
    let good_c15 = vec![
        MergeOrderRecord {
            repo: "paiml/forjar".into(),
            pr_number: 10,
            priority: MqPriority::Hotfix,
            enqueued_seq: 5,
        },
        MergeOrderRecord {
            repo: "paiml/forjar".into(),
            pr_number: 1,
            priority: MqPriority::Normal,
            enqueued_seq: 1,
        },
        MergeOrderRecord {
            repo: "paiml/forjar".into(),
            pr_number: 2,
            priority: MqPriority::Normal,
            enqueued_seq: 2,
        },
        MergeOrderRecord {
            repo: "paiml/aprender".into(),
            pr_number: 99,
            priority: MqPriority::Normal,
            enqueued_seq: 1,
        },
    ];
    assert!(check_c15_fifo_within_priority(&good_c15).is_ok());

    let mut bad_fifo = good_c15;
    bad_fifo.push(MergeOrderRecord {
        repo: "paiml/forjar".into(),
        pr_number: 3,
        priority: MqPriority::Normal,
        enqueued_seq: 2,
    });
    assert_eq!(
        check_c15_fifo_within_priority(&bad_fifo).unwrap_err().id,
        MqContractId::C15
    );
}

#[test]
fn c16_bisect_bounds_culprit_and_requeue_order() {
    let ok_bin = BisectRecord {
        batch_prs: vec![1, 2, 3, 4, 5, 6, 7, 8],
        first_failing_pr: 5,
        mode: BisectMode::Binary,
        rounds: 3,
        runs: 3,
        ejected_culprit: Some(5),
        requeued_prs: vec![1, 2, 3, 4, 6, 7, 8],
    };
    assert!(check_c16_bisect_isolation(&ok_bin).is_ok());

    let ok_par = BisectRecord {
        mode: BisectMode::ParallelPrefix,
        rounds: 1,
        runs: 7,
        ..ok_bin.clone()
    };
    assert!(check_c16_bisect_isolation(&ok_par).is_ok());

    // Size-1 singleton batch has ceil_log2(1) == 0 and b - 1 == 0
    let ok_one = BisectRecord {
        batch_prs: vec![42],
        first_failing_pr: 42,
        mode: BisectMode::Binary,
        rounds: 0,
        runs: 0,
        ejected_culprit: Some(42),
        requeued_prs: vec![],
    };
    assert!(check_c16_bisect_isolation(&ok_one).is_ok());

    let mut over_rounds = ok_bin.clone();
    over_rounds.rounds = 4;
    assert_eq!(
        check_c16_bisect_isolation(&over_rounds).unwrap_err().id,
        MqContractId::C16
    );
    let mut over_runs = ok_par;
    over_runs.runs = 8;
    assert_eq!(
        check_c16_bisect_isolation(&over_runs).unwrap_err().id,
        MqContractId::C16
    );
    let mut wrong_culprit = ok_bin.clone();
    wrong_culprit.ejected_culprit = Some(6);
    assert_eq!(
        check_c16_bisect_isolation(&wrong_culprit).unwrap_err().id,
        MqContractId::C16
    );
    let mut scrambled = ok_bin.clone();
    scrambled.requeued_prs.reverse();
    assert_eq!(
        check_c16_bisect_isolation(&scrambled).unwrap_err().id,
        MqContractId::C16
    );
    let mut empty = ok_bin.clone();
    empty.batch_prs.clear();
    assert_eq!(
        check_c16_bisect_isolation(&empty).unwrap_err().id,
        MqContractId::C16
    );
    // Non-empty batch whose first_failing_pr is NOT in batch_prs must be rejected
    let outsider = BisectRecord {
        batch_prs: vec![1, 2, 3],
        first_failing_pr: 99,
        mode: BisectMode::Binary,
        rounds: 2,
        runs: 2,
        ejected_culprit: Some(99),
        requeued_prs: vec![1, 2, 3],
    };
    assert_eq!(
        check_c16_bisect_isolation(&outsider).unwrap_err().id,
        MqContractId::C16
    );
    // Duplicate PR numbers in batch_prs must fail closed
    let dup_batch = BisectRecord {
        batch_prs: vec![1, 2, 2],
        first_failing_pr: 1,
        mode: BisectMode::Binary,
        rounds: 2,
        runs: 2,
        ejected_culprit: Some(1),
        requeued_prs: vec![2, 2],
    };
    let e_dup = check_c16_bisect_isolation(&dup_batch).unwrap_err();
    assert_eq!(e_dup.id, MqContractId::C16);
    assert!(e_dup.detail.contains("duplicate PR #2"));
}

#[test]
fn c17_c18_and_c25_pass_valid_traces_and_reject_violations() {
    let queued = [1, 2, 3];
    let ok_outcomes = vec![
        (1, PrOutcome::MergedOnce),
        (
            2,
            PrOutcome::Ejected {
                reason: "ci/test red".into(),
            },
        ),
        (3, PrOutcome::StillQueued),
    ];
    assert!(check_c17_conservation(&queued, &ok_outcomes).is_ok());
    // Duplicate PR in queued_prs breaks 1-to-1 conservation
    assert_eq!(
        check_c17_conservation(
            &[1, 1, 2],
            &[(1, PrOutcome::MergedOnce), (2, PrOutcome::StillQueued)]
        )
        .unwrap_err()
        .id,
        MqContractId::C17
    );

    let dup = vec![
        (1, PrOutcome::MergedOnce),
        (1, PrOutcome::MergedOnce),
        (2, PrOutcome::StillQueued),
        (3, PrOutcome::StillQueued),
    ];
    assert_eq!(
        check_c17_conservation(&queued, &dup).unwrap_err().id,
        MqContractId::C17
    );
    let blank_reason = vec![
        (1, PrOutcome::MergedOnce),
        (
            2,
            PrOutcome::Ejected {
                reason: "  ".into(),
            },
        ),
        (3, PrOutcome::StillQueued),
    ];
    assert_eq!(
        check_c17_conservation(&queued, &blank_reason)
            .unwrap_err()
            .id,
        MqContractId::C17
    );
    let dropped = vec![(1, PrOutcome::MergedOnce), (2, PrOutcome::StillQueued)];
    assert_eq!(
        check_c17_conservation(&queued, &dropped).unwrap_err().id,
        MqContractId::C17
    );
    let extra = vec![
        (1, PrOutcome::MergedOnce),
        (2, PrOutcome::StillQueued),
        (3, PrOutcome::StillQueued),
        (99, PrOutcome::MergedOnce),
    ];
    assert_eq!(
        check_c17_conservation(&queued, &extra).unwrap_err().id,
        MqContractId::C17
    );

    // C-18: non-empty spans, non-empty member list, matching non-blank base & PR heads
    assert_eq!(
        check_c18_head_freshness(&[]).unwrap_err().id,
        MqContractId::C18
    );
    let ok_fresh = vec![BatchFreshnessSpan {
        base_parent_sha: "b0".into(),
        observed_base_at_merge: "b0".into(),
        pr_heads: vec![(1, "h1".into(), "h1".into()), (2, "h2".into(), "h2".into())],
    }];
    assert!(check_c18_head_freshness(&ok_fresh).is_ok());
    let mut no_members = ok_fresh.clone();
    no_members[0].pr_heads.clear();
    assert_eq!(
        check_c18_head_freshness(&no_members).unwrap_err().id,
        MqContractId::C18
    );

    let mut moved_base = ok_fresh.clone();
    moved_base[0].observed_base_at_merge = "b1".into();
    assert_eq!(
        check_c18_head_freshness(&moved_base).unwrap_err().id,
        MqContractId::C18
    );
    let mut blank_base = ok_fresh.clone();
    blank_base[0].base_parent_sha = "  ".into();
    blank_base[0].observed_base_at_merge = "  ".into();
    let e_blank_base = check_c18_head_freshness(&blank_base).unwrap_err();
    assert_eq!(e_blank_base.id, MqContractId::C18);
    assert!(e_blank_base.detail.contains("blank base_parent_sha"));
    let mut moved_pr = ok_fresh.clone();
    moved_pr[0].pr_heads[1].2 = "h2-new".into();
    assert_eq!(
        check_c18_head_freshness(&moved_pr).unwrap_err().id,
        MqContractId::C18
    );
    let mut blank_pr = ok_fresh;
    blank_pr[0].pr_heads[0].1 = "".into();
    blank_pr[0].pr_heads[0].2 = "".into();
    let e_blank_pr = check_c18_head_freshness(&blank_pr).unwrap_err();
    assert_eq!(e_blank_pr.id, MqContractId::C18);
    assert!(e_blank_pr.detail.contains("blank built head"));

    // C-25: empty trace fails closed; entry gate validation across admitted entries
    assert_eq!(check_c25_entry_gate(&[]).unwrap_err().id, MqContractId::C25);
    let ok_entries = vec![good_entry(1, "s1"), good_entry(2, "s2")];
    assert!(check_c25_entry_gate(&ok_entries).is_ok());

    let mut no_ticket = good_entry(3, "s3");
    no_ticket.pmat_ticket = None;
    let mut no_receipt = good_entry(4, "s4");
    no_receipt.receipt = None;
    let mut waived = good_entry(5, "s5");
    waived.receipt.as_mut().expect("r").waived = true;
    let mut stale_sha = good_entry(6, "s6");
    stale_sha.receipt.as_mut().expect("r").reviewed_sha = "old".into();
    let mut self_review = good_entry(7, "s7");
    self_review.receipt.as_mut().expect("r").lane_models[0] = "gemini-4-neon-high".into();
    for bad in [no_ticket, no_receipt, waived, stale_sha, self_review] {
        assert_eq!(
            check_c25_entry_gate(&[good_entry(1, "s1"), bad])
                .unwrap_err()
                .id,
            MqContractId::C25
        );
    }
}

#[test]
fn c14_c15_and_c18_reject_blank_repo_padded_shas_and_duplicate_pr_heads() {
    // C-14: blank repo and whitespace-padded SHAs (even when identical)
    let e_c14_repo = check_c14_tested_sha(&[MergeSpan {
        repo: "   ".into(),
        tested_sha: "abc".into(),
        new_base_sha: "abc".into(),
        all_required_checks_green: true,
    }])
    .unwrap_err();
    assert_eq!(e_c14_repo.id, MqContractId::C14);
    assert!(e_c14_repo.detail.contains("blank repo"));

    for (tested, new_base) in [(" abc ", "abc"), ("abc", " abc "), (" abc ", " abc ")] {
        let e_c14_pad = check_c14_tested_sha(&[MergeSpan {
            repo: "paiml/forjar".into(),
            tested_sha: tested.into(),
            new_base_sha: new_base.into(),
            all_required_checks_green: true,
        }])
        .unwrap_err();
        assert_eq!(e_c14_pad.id, MqContractId::C14);
        assert!(e_c14_pad.detail.contains("whitespace-padded SHA"));
    }

    // C-15: blank repo
    let e_c15_repo = check_c15_fifo_within_priority(&[MergeOrderRecord {
        repo: " ".into(),
        pr_number: 1,
        priority: MqPriority::Normal,
        enqueued_seq: 1,
    }])
    .unwrap_err();
    assert_eq!(e_c15_repo.id, MqContractId::C15);
    assert!(e_c15_repo.detail.contains("blank repo"));

    // C-18: padded base SHA (first-only, second-only, both), padded PR head SHA (first-only, second-only, both), and duplicate PR
    for (base_parent, obs_base) in [(" b0 ", "b0"), ("b0", " b0 "), (" b0 ", " b0 ")] {
        let e_c18_base = check_c18_head_freshness(&[BatchFreshnessSpan {
            base_parent_sha: base_parent.into(),
            observed_base_at_merge: obs_base.into(),
            pr_heads: vec![(1, "h1".into(), "h1".into())],
        }])
        .unwrap_err();
        assert_eq!(e_c18_base.id, MqContractId::C18);
        assert!(e_c18_base.detail.contains("whitespace-padded base SHA"));
    }

    for (built, obs) in [(" h1 ", "h1"), ("h1", " h1 "), (" h1 ", " h1 ")] {
        let e_c18_pr = check_c18_head_freshness(&[BatchFreshnessSpan {
            base_parent_sha: "b0".into(),
            observed_base_at_merge: "b0".into(),
            pr_heads: vec![(1, built.into(), obs.into())],
        }])
        .unwrap_err();
        assert_eq!(e_c18_pr.id, MqContractId::C18);
        assert!(e_c18_pr.detail.contains("whitespace-padded head SHA"));
    }

    let e_c18_dup = check_c18_head_freshness(&[BatchFreshnessSpan {
        base_parent_sha: "b0".into(),
        observed_base_at_merge: "b0".into(),
        pr_heads: vec![(1, "h1".into(), "h1".into()), (1, "h1".into(), "h1".into())],
    }])
    .unwrap_err();
    assert_eq!(e_c18_dup.id, MqContractId::C18);
    assert!(e_c18_dup.detail.contains("duplicate PR #1"));
}
