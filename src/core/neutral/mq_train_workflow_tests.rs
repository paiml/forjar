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
fn green_train_merges_prs_and_enforces_failure_over_pending_precedence() {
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
    assert_eq!(verify_replay(&[], &[]), Err(TrainError::EmptyTrace));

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

    // Failing or Pending on EITHER first or last check prevents merge and keeps PRs open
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
            assert_eq!(gh_bad.get_ref("paiml/forjar", "main").unwrap(), "base0");
            for &pr in &prs {
                assert_eq!(
                    gh_bad.get_pr("paiml/forjar", pr).unwrap().state,
                    PrState::Open
                );
            }
            assert!(matches!(
                verify_replay(&r1.trace, &res.trace),
                Err(TrainError::ReplayDivergence { step_index, .. }) if step_index == expected_div_idx
            ));
        }
    }

    // Failure takes precedence over Pending regardless of check order
    for (first, second) in [
        (CheckConclusion::Pending, CheckConclusion::Failure),
        (CheckConclusion::Failure, CheckConclusion::Pending),
    ] {
        let (mut gh_mix, _) = fresh_model();
        let res = run_train_cycle(&mut gh_mix, &spec, |_, _, chk| {
            if chk == "ci/gate" {
                first
            } else {
                second
            }
        })
        .expect("mixed");
        assert_eq!(res.merged_sha, None);
        assert_eq!(
            res.trace.last().map(|t| t.step),
            Some(TrainStep::BisectRequired)
        );
        assert!(res.trace.iter().any(|t| t.detail.ends_with("=failure")));
        assert!(res.trace.iter().any(|t| t.detail.ends_with("=pending")));
    }
}

#[test]
fn pending_then_success_rerun_on_same_model_merges_cleanly() {
    let (mut gh_rerun, prs_rr) = fresh_model();
    let spec_rr = spec_for("main", &prs_rr, &["ci/gate", "gate"]);
    let pend = run_train_cycle(&mut gh_rerun, &spec_rr, |_, _, chk| {
        if chk == "gate" {
            CheckConclusion::Pending
        } else {
            CheckConclusion::Success
        }
    })
    .expect("pend");
    assert_eq!(pend.merged_sha, None);
    assert_eq!(pend.trace[1].detail, "ci/gate=success");
    assert_eq!(pend.trace[2].detail, "gate=pending");
    let settled =
        run_train_cycle(&mut gh_rerun, &spec_rr, |_, _, _| CheckConclusion::Success).expect("ok");
    assert_eq!(settled.tested_sha, pend.tested_sha);
    assert_eq!(
        settled.merged_sha.as_deref(),
        Some(settled.tested_sha.as_str())
    );
    assert_eq!(settled.trace[2].detail, "gate=success");
    assert_eq!(
        gh_rerun.get_ref("paiml/forjar", "main").unwrap(),
        settled.tested_sha
    );
    for &pr in &prs_rr {
        assert_eq!(
            gh_rerun.get_pr("paiml/forjar", pr).unwrap().state,
            PrState::Merged
        );
    }
}

fn spec_for<'a>(base: &'a str, b: &'a [u64], chks: &'a [&'a str]) -> TrainSpec<'a> {
    TrainSpec {
        token: "tok-merge",
        repo: "paiml/forjar",
        base_ref: base,
        batch_prs: b,
        required_checks: chks,
    }
}

#[test]
fn rejects_unauthorized_token_upfront_invalid_inputs_and_closed_pr() {
    let (mut gh, prs) = fresh_model();
    let p0 = prs[0];
    let dup = [p0, p0];
    let one = [p0];
    let ok_cb = |_: &mut ModelGitHub, _: &str, _: &str| CheckConclusion::Success;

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
        assert_eq!(gh.get_ref("paiml/forjar", "main").unwrap(), "base0");
        assert_eq!(gh.get_pr("paiml/forjar", p0).unwrap().state, PrState::Open);
    }

    assert_eq!(
        run_train_cycle(&mut gh, &spec_for("main", &[], &["gate"]), ok_cb),
        Err(TrainError::EmptyBatch)
    );
    assert_eq!(
        run_train_cycle(&mut gh, &spec_for("main", &dup, &["gate"]), ok_cb),
        Err(TrainError::DuplicatePr(p0))
    );
    assert_eq!(
        run_train_cycle(&mut gh, &spec_for("main", &one, &[]), ok_cb),
        Err(TrainError::NoRequiredChecks)
    );
    for bad_chk in ["  ", " gate", "gate "] {
        assert_eq!(
            run_train_cycle(&mut gh, &spec_for("main", &one, &[bad_chk]), ok_cb),
            Err(TrainError::InvalidCheckName(bad_chk.to_owned()))
        );
    }
    assert_eq!(
        run_train_cycle(&mut gh, &spec_for("main", &one, &["gate", "gate"]), ok_cb),
        Err(TrainError::DuplicateCheck("gate".into()))
    );
    assert!(matches!(
        run_train_cycle(&mut gh, &spec_for("main", &[999], &["gate"]), ok_cb),
        Err(TrainError::GitHub(ModelGitHubError::PrNotFound(999)))
    ));
    assert_eq!(
        run_train_cycle(&mut gh, &spec_for("dev", &one, &["gate"]), ok_cb),
        Err(TrainError::BaseRefMismatch {
            pr: p0,
            expected: "dev".into(),
            actual: "main".into(),
        })
    );
    gh.close_pr("paiml/forjar", p0).expect("close");
    assert_eq!(
        run_train_cycle(&mut gh, &spec_for("main", &one, &["gate"]), ok_cb),
        Err(TrainError::PrNotOpen(p0))
    );
}

#[test]
fn cycle_level_c18_base_cas_c14_and_exact_display_messages() {
    // Mid-test PR head move caught by verify_pre_merge_state (C-18)
    let (mut gh_move, prs) = fresh_model();
    let p0 = prs[0];
    let orig_head = gh_move.get_pr("paiml/forjar", p0).unwrap().head_sha.clone();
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

    // Mid-test base_ref advance caught by CAS fast-forward; PRs remain Open
    let (mut gh_base, prs_base) = fresh_model();
    let spec_base = TrainSpec {
        token: "tok-merge",
        repo: "paiml/forjar",
        base_ref: "main",
        batch_prs: &prs_base,
        required_checks: &["gate"],
    };
    let mut ext_sha = String::new();
    let base_err = run_train_cycle(&mut gh_base, &spec_base, |gh, _, _| {
        let ext = gh
            .create_commit("paiml/forjar", "base0", "external-land")
            .expect("ext");
        gh.fast_forward_ref("tok-merge", "paiml/forjar", "main", "base0", &ext)
            .expect("ff");
        ext_sha = ext;
        CheckConclusion::Success
    })
    .unwrap_err();
    assert_eq!(
        base_err,
        TrainError::GitHub(ModelGitHubError::CasMismatch {
            reference: "main".into(),
            expected: "base0".into(),
            actual: ext_sha.clone(),
        })
    );
    assert_eq!(gh_base.get_ref("paiml/forjar", "main").unwrap(), ext_sha);
    for &pr in &prs_base {
        assert_eq!(
            gh_base.get_pr("paiml/forjar", pr).unwrap().state,
            PrState::Open
        );
    }

    // Mid-test PR retarget and close caught before merge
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

    // Cycle-level faulty-lander C-14 violation + direct check_c14 whitespace/mismatch guards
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

    assert!(check_c14("sha1", "sha1").is_ok());
    for (t, l) in [("", ""), ("  ", "  "), ("sha1", ""), ("sha1", "sha2")] {
        assert_eq!(
            check_c14(t, l),
            Err(TrainError::C14Violation {
                tested: t.into(),
                landed: l.into(),
            })
        );
    }

    let cases: [(TrainError, &str); 12] = [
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
            TrainError::EmptyTrace,
            "recorded replay trace must not be empty",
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

#[test]
fn train_trace_and_run_result_deny_unknown_fields() {
    let entry = TrainTraceEntry {
        step: TrainStep::Form,
        sha: "sha1".into(),
        detail: "formed".into(),
    };
    let e_val = serde_json::to_value(&entry).expect("entry-val");
    assert_eq!(
        serde_json::from_value::<TrainTraceEntry>(e_val.clone()).expect("valid entry roundtrip"),
        entry
    );
    let mut e_bad = e_val;
    e_bad["extra_trace_key"] = serde_json::json!(1);
    assert!(serde_json::from_value::<TrainTraceEntry>(e_bad)
        .unwrap_err()
        .to_string()
        .contains("extra_trace_key"));

    let run = TrainRunResult {
        repo: "paiml/forjar".into(),
        base_ref: "main".into(),
        batch_prs: vec![1],
        tested_sha: "sha1".into(),
        merged_sha: Some("sha1".into()),
        trace: vec![entry],
    };
    let r_val = serde_json::to_value(&run).expect("run-val");
    assert_eq!(
        serde_json::from_value::<TrainRunResult>(r_val.clone()).expect("valid run roundtrip"),
        run
    );
    let mut top_bad = r_val.clone();
    top_bad["extra_run_key"] = serde_json::json!(true);
    assert!(serde_json::from_value::<TrainRunResult>(top_bad)
        .unwrap_err()
        .to_string()
        .contains("extra_run_key"));

    let mut nested_bad = r_val;
    nested_bad["trace"][0]["extra_nested_key"] = serde_json::json!("x");
    assert!(serde_json::from_value::<TrainRunResult>(nested_bad)
        .unwrap_err()
        .to_string()
        .contains("extra_nested_key"));
}
