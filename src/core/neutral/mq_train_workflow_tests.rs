use super::*;

fn fresh_model() -> (ModelGitHub, Vec<u64>) {
    let mut gh = ModelGitHub::new("tok-merge").expect("gh");
    gh.init_repo("paiml/forjar", "main", "base0").expect("init");
    let c1 = gh
        .create_commit("paiml/forjar", "base0", "pr1")
        .expect("c1");
    let c2 = gh
        .create_commit("paiml/forjar", "base0", "pr2")
        .expect("c2");
    let p1 = gh
        .open_pr("paiml/forjar", "P1", &c1, "main", Some("PMAT-1579"))
        .expect("p1");
    let p2 = gh
        .open_pr("paiml/forjar", "P2", &c2, "main", Some("PMAT-1579"))
        .expect("p2");
    (gh, vec![p1, p2])
}

#[test]
fn green_train_merges_prs_and_distinguishes_pending_vs_failure_checks() {
    let (mut gh1, prs) = fresh_model();
    let (mut gh2, _) = fresh_model();
    let spec = TrainSpec {
        token: "tok-merge",
        repo: "paiml/forjar",
        base_ref: "main",
        batch_prs: &prs,
        required_checks: &["ci/gate", "gate"],
    };
    let r1 = run_train_cycle(&mut gh1, &spec, |_, _, _| CheckConclusion::Success).expect("r1");
    let r2 = run_train_cycle(&mut gh2, &spec, |_, _, _| CheckConclusion::Success).expect("r2");
    assert_eq!(r1.merged_sha.as_deref(), Some(r1.tested_sha.as_str()));
    assert_eq!(
        gh1.get_ref("paiml/forjar", "main").expect("ref"),
        r1.tested_sha
    );
    for &pr in &prs {
        assert_eq!(
            gh1.get_pr("paiml/forjar", pr).expect("pr").state,
            PrState::Merged
        );
    }
    let persisted = serde_json::to_string(&r1.trace).expect("ser");
    let decoded: Vec<TrainTraceEntry> = serde_json::from_str(&persisted).expect("de");
    assert!(verify_replay(&decoded, &r2.trace).is_ok());

    assert_eq!(
        run_train_cycle(&mut gh1, &spec, |_, _, _| CheckConclusion::Success),
        Err(TrainError::PrNotOpen(prs[0]))
    );
    assert!(matches!(
        verify_replay(&r1.trace, &r1.trace[..2]),
        Err(TrainError::ReplayDivergence { step_index: 2, .. })
    ));
    assert!(matches!(
        verify_replay(&r1.trace[..2], &r1.trace),
        Err(TrainError::ReplayDivergence { step_index: 2, .. })
    ));

    // Failing or Pending on EITHER first ("ci/gate") OR last ("gate") check prevents merge,
    // keeps PRs open, runs both checks, and distinguishes BisectRequired vs ChecksPending
    for (target_chk, expected_div_idx) in [("ci/gate", 1usize), ("gate", 2usize)] {
        for (conclusion, expected_step) in [
            (CheckConclusion::Failure, TrainStep::BisectRequired),
            (CheckConclusion::Pending, TrainStep::ChecksPending),
        ] {
            let (mut gh_bad, _) = fresh_model();
            let mut ran = Vec::new();
            let res = run_train_cycle(&mut gh_bad, &spec, |_, _, chk| {
                ran.push(chk.to_owned());
                if chk == target_chk {
                    conclusion
                } else {
                    CheckConclusion::Success
                }
            })
            .expect("non-green");
            assert_eq!(ran, vec!["ci/gate".to_owned(), "gate".to_owned()]);
            assert_eq!(res.merged_sha, None);
            assert_eq!(res.trace.last().map(|t| t.step), Some(expected_step));
            assert_eq!(
                gh_bad.get_ref("paiml/forjar", "main").expect("ref"),
                "base0"
            );
            for &pr in &prs {
                assert_eq!(
                    gh_bad.get_pr("paiml/forjar", pr).expect("pr").state,
                    PrState::Open
                );
            }
            assert!(matches!(
                verify_replay(&r1.trace, &res.trace),
                Err(TrainError::ReplayDivergence { step_index, .. }) if step_index == expected_div_idx
            ));
        }
    }
}

#[test]
fn rejects_unauthorized_token_upfront_invalid_inputs_and_closed_pr() {
    let (mut gh, prs) = fresh_model();
    let p0 = prs[0];
    let dup = [p0, p0];
    let one = [p0];
    let mk = |tok: &'static str,
              base: &'static str,
              b: &'static [u64],
              chks: &'static [&'static str]| TrainSpec {
        token: tok,
        repo: "paiml/forjar",
        base_ref: base,
        batch_prs: b,
        required_checks: chks,
    };

    for conclusion in [CheckConclusion::Success, CheckConclusion::Failure] {
        let events_before = gh.events().len();
        let mut callback_calls = 0usize;
        let bad_tok = TrainSpec {
            token: "wrong-token",
            repo: "paiml/forjar",
            base_ref: "main",
            batch_prs: &prs,
            required_checks: &["gate"],
        };
        assert!(matches!(
            run_train_cycle(&mut gh, &bad_tok, |_, _, _| {
                callback_calls += 1;
                conclusion
            }),
            Err(TrainError::GitHub(ModelGitHubError::Unauthorized(_)))
        ));
        assert_eq!(callback_calls, 0);
        assert_eq!(gh.events().len(), events_before);
        assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), "base0");
        assert_eq!(
            gh.get_pr("paiml/forjar", p0).expect("p0").state,
            PrState::Open
        );
    }

    assert_eq!(
        run_train_cycle(
            &mut gh,
            &mk("tok-merge", "main", &[], &["gate"]),
            |_, _, _| CheckConclusion::Success
        ),
        Err(TrainError::EmptyBatch)
    );
    assert_eq!(
        run_train_cycle(
            &mut gh,
            &TrainSpec {
                token: "tok-merge",
                repo: "paiml/forjar",
                base_ref: "main",
                batch_prs: &dup,
                required_checks: &["gate"],
            },
            |_, _, _| CheckConclusion::Success
        ),
        Err(TrainError::DuplicatePr(p0))
    );
    assert_eq!(
        run_train_cycle(
            &mut gh,
            &TrainSpec {
                token: "tok-merge",
                repo: "paiml/forjar",
                base_ref: "main",
                batch_prs: &one,
                required_checks: &[],
            },
            |_, _, _| CheckConclusion::Success
        ),
        Err(TrainError::NoRequiredChecks)
    );
    for bad_chk in ["  ", " gate", "gate "] {
        assert_eq!(
            run_train_cycle(
                &mut gh,
                &TrainSpec {
                    token: "tok-merge",
                    repo: "paiml/forjar",
                    base_ref: "main",
                    batch_prs: &one,
                    required_checks: &[bad_chk],
                },
                |_, _, _| CheckConclusion::Success
            ),
            Err(TrainError::InvalidCheckName(bad_chk.to_owned()))
        );
    }
    assert_eq!(
        run_train_cycle(
            &mut gh,
            &TrainSpec {
                token: "tok-merge",
                repo: "paiml/forjar",
                base_ref: "main",
                batch_prs: &one,
                required_checks: &["gate", "gate"],
            },
            |_, _, _| CheckConclusion::Success
        ),
        Err(TrainError::DuplicateCheck("gate".into()))
    );
    assert!(matches!(
        run_train_cycle(
            &mut gh,
            &mk("tok-merge", "main", &[999], &["gate"]),
            |_, _, _| CheckConclusion::Success
        ),
        Err(TrainError::GitHub(ModelGitHubError::PrNotFound(999)))
    ));
    assert_eq!(
        run_train_cycle(
            &mut gh,
            &TrainSpec {
                token: "tok-merge",
                repo: "paiml/forjar",
                base_ref: "dev",
                batch_prs: &one,
                required_checks: &["gate"],
            },
            |_, _, _| CheckConclusion::Success
        ),
        Err(TrainError::BaseRefMismatch {
            pr: p0,
            expected: "dev".into(),
            actual: "main".into(),
        })
    );

    gh.close_pr("paiml/forjar", p0).expect("close");
    assert_eq!(
        run_train_cycle(
            &mut gh,
            &TrainSpec {
                token: "tok-merge",
                repo: "paiml/forjar",
                base_ref: "main",
                batch_prs: &one,
                required_checks: &["gate"],
            },
            |_, _, _| CheckConclusion::Success
        ),
        Err(TrainError::PrNotOpen(p0))
    );
}

#[test]
fn cycle_level_c18_head_move_c14_violation_and_exact_display_messages() {
    // End-to-end cycle test: PR head moves DURING run_checks -> run_train_cycle rejects with
    // PrHeadMoved (kills deleting verify_pre_merge_state) and leaves main + PRs untouched
    let (mut gh_move, prs) = fresh_model();
    let p0 = prs[0];
    let orig_head = gh_move
        .get_pr("paiml/forjar", p0)
        .expect("p0")
        .head_sha
        .clone();
    let spec = TrainSpec {
        token: "tok-merge",
        repo: "paiml/forjar",
        base_ref: "main",
        batch_prs: &prs,
        required_checks: &["gate"],
    };
    let mut moved_to = String::new();
    let err = run_train_cycle(&mut gh_move, &spec, |gh, _, _| {
        let extra = gh
            .create_commit("paiml/forjar", &orig_head, "mid-test-push")
            .expect("extra");
        gh.update_pr_head("paiml/forjar", p0, &extra).expect("upd");
        moved_to = extra;
        CheckConclusion::Success
    })
    .unwrap_err();
    assert_eq!(
        err,
        TrainError::PrHeadMoved {
            pr: p0,
            tested_head: orig_head,
            live_head: moved_to,
        }
    );
    assert_eq!(gh_move.get_ref("paiml/forjar", "main").unwrap(), "base0");
    assert_eq!(
        gh_move.get_pr("paiml/forjar", p0).unwrap().state,
        PrState::Open
    );

    // End-to-end cycle test: PR retargeted or closed DURING run_checks is rejected before merge
    let (mut gh_ret, prs_ret) = fresh_model();
    gh_ret
        .create_branch("tok-merge", "paiml/forjar", "dev", "base0")
        .expect("dev");
    let spec_ret = TrainSpec {
        token: "tok-merge",
        repo: "paiml/forjar",
        base_ref: "main",
        batch_prs: &prs_ret,
        required_checks: &["gate"],
    };
    assert_eq!(
        run_train_cycle(&mut gh_ret, &spec_ret, |gh, _, _| {
            gh.retarget_pr("paiml/forjar", prs_ret[0], "dev")
                .expect("ret");
            CheckConclusion::Success
        }),
        Err(TrainError::BaseRefMismatch {
            pr: prs_ret[0],
            expected: "main".into(),
            actual: "dev".into(),
        })
    );
    let (mut gh_cls, prs_cls) = fresh_model();
    let spec_cls = TrainSpec {
        token: "tok-merge",
        repo: "paiml/forjar",
        base_ref: "main",
        batch_prs: &prs_cls,
        required_checks: &["gate"],
    };
    assert_eq!(
        run_train_cycle(&mut gh_cls, &spec_cls, |gh, _, _| {
            gh.close_pr("paiml/forjar", prs_cls[0]).expect("close");
            CheckConclusion::Success
        }),
        Err(TrainError::PrNotOpen(prs_cls[0]))
    );

    // Cycle-level C-14 test: faulty lander returning wrong SHA triggers C14Violation
    // (kills deleting check_c14 inside execute_train_cycle)
    let (mut gh_c14, prs_c14) = fresh_model();
    let spec_c14 = TrainSpec {
        token: "tok-merge",
        repo: "paiml/forjar",
        base_ref: "main",
        batch_prs: &prs_c14,
        required_checks: &["gate"],
    };
    let c14_err = execute_train_cycle(
        &mut gh_c14,
        &spec_c14,
        |_, _, _| CheckConclusion::Success,
        |_, _, _, _| Ok("diverged-sha".to_owned()),
    )
    .unwrap_err();
    assert!(matches!(
        c14_err,
        TrainError::C14Violation { ref tested, ref landed }
            if !tested.is_empty() && landed == "diverged-sha"
    ));

    // Direct check_c14 blank and mismatch guards
    assert!(check_c14("sha1", "sha1").is_ok());
    assert_eq!(
        check_c14("", ""),
        Err(TrainError::C14Violation {
            tested: "".into(),
            landed: "".into(),
        })
    );

    let cases: [(TrainError, &str); 11] = [
        (
            TrainError::EmptyBatch,
            "train workflow requires at least one PR",
        ),
        (TrainError::DuplicatePr(7), "duplicate PR #7 in train batch"),
        (
            TrainError::NoRequiredChecks,
            "train workflow requires at least one check",
        ),
        (
            TrainError::InvalidCheckName(" gate".into()),
            "required check name ' gate' must be non-blank and trimmed",
        ),
        (
            TrainError::DuplicateCheck("ci".into()),
            "duplicate required check 'ci' in train spec",
        ),
        (TrainError::PrNotOpen(8), "PR #8 is not open"),
        (
            TrainError::BaseRefMismatch {
                pr: 9,
                expected: "main".into(),
                actual: "dev".into(),
            },
            "PR #9 targets 'dev', expected 'main'",
        ),
        (
            TrainError::PrHeadMoved {
                pr: 10,
                tested_head: "h1".into(),
                live_head: "h2".into(),
            },
            "PR #10 head moved during test: tested 'h1' != live 'h2' (C-18)",
        ),
        (
            TrainError::C14Violation {
                tested: "aaa".into(),
                landed: "bbb".into(),
            },
            "C-14 violation: landed SHA 'bbb' != tested 'aaa'",
        ),
        (
            TrainError::ReplayDivergence {
                step_index: 3,
                expected: "exp".into(),
                actual: "act".into(),
            },
            "replay diverged at step 3: expected exp, got act",
        ),
        (
            TrainError::GitHub(ModelGitHubError::PrNotFound(42)),
            "github model error: PR #42 not found",
        ),
    ];
    for (err, expected) in cases {
        assert_eq!(err.to_string(), expected);
    }
}
