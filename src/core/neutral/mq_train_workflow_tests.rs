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
fn green_train_merges_prs_enforces_c14_and_replays_deterministically() {
    let (mut gh1, prs) = fresh_model();
    let (mut gh2, _) = fresh_model();
    let spec = TrainSpec {
        token: "tok-merge",
        repo: "paiml/forjar",
        base_ref: "main",
        batch_prs: &prs,
        required_checks: &["ci/gate", "gate"],
    };
    let r1 = run_train_cycle(&mut gh1, &spec, |_, _| CheckConclusion::Success).expect("r1");
    let r2 = run_train_cycle(&mut gh2, &spec, |_, _| CheckConclusion::Success).expect("r2");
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
    assert!(verify_replay(&r1.trace, &r2.trace).is_ok());

    // Re-running on already-merged PRs fails with PrNotOpen
    assert_eq!(
        run_train_cycle(&mut gh1, &spec, |_, _| CheckConclusion::Success),
        Err(TrainError::PrNotOpen(prs[0]))
    );

    // Length mismatch in either direction is detected at index 2
    assert!(matches!(
        verify_replay(&r1.trace, &r1.trace[..2]),
        Err(TrainError::ReplayDivergence { step_index: 2, .. })
    ));
    assert!(matches!(
        verify_replay(&r1.trace[..2], &r1.trace),
        Err(TrainError::ReplayDivergence { step_index: 2, .. })
    ));

    // Non-Success check (Failure or Pending) does not fast-forward and leaves PRs open
    for bad in [CheckConclusion::Failure, CheckConclusion::Pending] {
        let (mut gh_bad, _) = fresh_model();
        let res = run_train_cycle(&mut gh_bad, &spec, |_, chk| {
            if chk == "gate" {
                bad
            } else {
                CheckConclusion::Success
            }
        })
        .expect("red");
        assert_eq!(res.merged_sha, None);
        assert_eq!(
            res.trace.last().map(|t| t.step),
            Some(TrainStep::BisectRequired)
        );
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
            Err(TrainError::ReplayDivergence { step_index: 2, .. })
        ));
    }
}

#[test]
fn rejects_invalid_inputs_closed_pr_wrong_base_and_unauthorized_token() {
    let (mut gh, prs) = fresh_model();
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
    assert_eq!(
        run_train_cycle(&mut gh, &mk("tok-merge", "main", &[], &["gate"]), |_, _| {
            CheckConclusion::Success
        }),
        Err(TrainError::EmptyBatch)
    );
    assert_eq!(
        run_train_cycle(
            &mut gh,
            &mk("tok-merge", "main", &[1, 1], &["gate"]),
            |_, _| CheckConclusion::Success
        ),
        Err(TrainError::DuplicatePr(1))
    );
    assert_eq!(
        run_train_cycle(&mut gh, &mk("tok-merge", "main", &[1], &[]), |_, _| {
            CheckConclusion::Success
        }),
        Err(TrainError::NoRequiredChecks)
    );
    assert_eq!(
        run_train_cycle(&mut gh, &mk("tok-merge", "main", &[1], &["  "]), |_, _| {
            CheckConclusion::Success
        }),
        Err(TrainError::BlankCheckName)
    );
    assert_eq!(
        run_train_cycle(
            &mut gh,
            &mk("tok-merge", "main", &[1], &["gate", "gate"]),
            |_, _| CheckConclusion::Success
        ),
        Err(TrainError::DuplicateCheck("gate".into()))
    );
    assert!(matches!(
        run_train_cycle(
            &mut gh,
            &mk("tok-merge", "main", &[999], &["gate"]),
            |_, _| CheckConclusion::Success
        ),
        Err(TrainError::GitHub(ModelGitHubError::PrNotFound(999)))
    ));
    assert_eq!(
        run_train_cycle(&mut gh, &mk("tok-merge", "dev", &[1], &["gate"]), |_, _| {
            CheckConclusion::Success
        }),
        Err(TrainError::BaseRefMismatch {
            pr: 1,
            expected: "dev".into(),
            actual: "main".into(),
        })
    );

    // Wrong App token leaves main untouched and PRs still Open
    let bad_tok = TrainSpec {
        token: "wrong-token",
        repo: "paiml/forjar",
        base_ref: "main",
        batch_prs: &prs,
        required_checks: &["gate"],
    };
    assert!(matches!(
        run_train_cycle(&mut gh, &bad_tok, |_, _| CheckConclusion::Success),
        Err(TrainError::GitHub(ModelGitHubError::Unauthorized(_)))
    ));
    assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), "base0");
    assert_eq!(
        gh.get_pr("paiml/forjar", prs[0]).expect("p1").state,
        PrState::Open
    );

    // Closed PR is rejected end-to-end with PrNotOpen
    gh.close_pr("paiml/forjar", prs[0]).expect("close");
    assert_eq!(
        run_train_cycle(
            &mut gh,
            &mk("tok-merge", "main", &[1], &["gate"]),
            |_, _| { CheckConclusion::Success }
        ),
        Err(TrainError::PrNotOpen(1))
    );
}

#[test]
fn check_c14_guards_and_error_display_diagnostics() {
    assert!(check_c14("sha1", "sha1").is_ok());
    assert_eq!(
        check_c14("sha1", "sha2"),
        Err(TrainError::C14Violation {
            tested: "sha1".into(),
            landed: "sha2".into(),
        })
    );
    assert_eq!(
        check_c14("", ""),
        Err(TrainError::C14Violation {
            tested: "".into(),
            landed: "".into(),
        })
    );
    assert_eq!(
        check_c14("  ", "  "),
        Err(TrainError::C14Violation {
            tested: "  ".into(),
            landed: "  ".into(),
        })
    );

    let cases: [(TrainError, &str); 10] = [
        (TrainError::EmptyBatch, "at least one PR"),
        (TrainError::DuplicatePr(7), "duplicate PR #7"),
        (TrainError::NoRequiredChecks, "at least one check"),
        (TrainError::BlankCheckName, "must be non-blank"),
        (TrainError::DuplicateCheck("ci".into()), "check 'ci'"),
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
            "step 3: expected exp, got act",
        ),
        (
            TrainError::GitHub(ModelGitHubError::PrNotFound(42)),
            "PR #42 not found",
        ),
    ];
    for (err, expected) in cases {
        let msg = err.to_string();
        assert!(
            msg.contains(expected),
            "expected '{expected}' in Display output '{msg}'"
        );
    }
}
