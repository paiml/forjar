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
fn c14_and_c15_pass_valid_traces_and_kill_seeded_mutants() {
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

    let mut bad_blank = good_c14.clone();
    bad_blank[0].tested_sha = "  ".into();
    assert_eq!(
        check_c14_tested_sha(&bad_blank).unwrap_err().id,
        MqContractId::C14
    );

    let mut bad_red = good_c14;
    bad_red[0].all_required_checks_green = false;
    assert_eq!(
        check_c14_tested_sha(&bad_red).unwrap_err().id,
        MqContractId::C14
    );

    // C-15: Hotfix and Normal sequences are independent per repo, and repos are independent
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
    let mut empty = ok_bin;
    empty.batch_prs.clear();
    assert_eq!(
        check_c16_bisect_isolation(&empty).unwrap_err().id,
        MqContractId::C16
    );
}

#[test]
fn c17_c18_and_c25_pass_valid_traces_and_kill_seeded_mutants() {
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

    // C-18: base parent and every member PR head match observed live SHAs (and non-blank)
    let ok_fresh = vec![BatchFreshnessSpan {
        base_parent_sha: "b0".into(),
        observed_base_at_merge: "b0".into(),
        pr_heads: vec![(1, "h1".into(), "h1".into()), (2, "h2".into(), "h2".into())],
    }];
    assert!(check_c18_head_freshness(&ok_fresh).is_ok());

    let mut moved_base = ok_fresh.clone();
    moved_base[0].observed_base_at_merge = "b1".into();
    assert_eq!(
        check_c18_head_freshness(&moved_base).unwrap_err().id,
        MqContractId::C18
    );
    let mut blank_base = ok_fresh.clone();
    blank_base[0].base_parent_sha = "  ".into();
    blank_base[0].observed_base_at_merge = "  ".into();
    assert_eq!(
        check_c18_head_freshness(&blank_base).unwrap_err().id,
        MqContractId::C18
    );
    let mut moved_pr = ok_fresh.clone();
    moved_pr[0].pr_heads[1].2 = "h2-new".into();
    assert_eq!(
        check_c18_head_freshness(&moved_pr).unwrap_err().id,
        MqContractId::C18
    );
    let mut blank_pr = ok_fresh;
    blank_pr[0].pr_heads[0].1 = "".into();
    blank_pr[0].pr_heads[0].2 = "".into();
    assert_eq!(
        check_c18_head_freshness(&blank_pr).unwrap_err().id,
        MqContractId::C18
    );

    // C-25: entry gate validation across admitted entries
    let ok_entries = vec![good_entry(1, "s1"), good_entry(2, "s2")];
    assert!(check_c25_entry_gate(&ok_entries).is_ok());

    let mut bad_entry = good_entry(3, "s3");
    bad_entry.pmat_ticket = None;
    assert_eq!(
        check_c25_entry_gate(&[good_entry(1, "s1"), bad_entry])
            .unwrap_err()
            .id,
        MqContractId::C25
    );
}
