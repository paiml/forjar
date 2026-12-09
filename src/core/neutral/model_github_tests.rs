use super::{CheckConclusion as C, ModelGitHubError as E, *};
use crate::core::neutral::model_github_ops::CasUpdate;

#[test]
fn model_github_cas_descendant_ff_noop_and_unique_shas() {
    assert!(matches!(ModelGitHub::new(""), Err(E::InvalidInput(_))));
    let mut gh = ModelGitHub::new("app-secret-tok").expect("gh");
    let dbg = format!("{gh:?}");
    assert!(dbg.contains("<redacted>") && !dbg.contains("app-secret-tok"));
    assert!(matches!(
        gh.init_repo("", "main", "0"),
        Err(E::InvalidInput(_))
    ));
    gh.init_repo("paiml/forjar", "main", "000000000000")
        .expect("init");
    assert!(matches!(
        gh.init_repo("paiml/forjar", "main", "1111"),
        Err(E::InvalidInput(_))
    ));
    let c1 = gh
        .create_commit("paiml/forjar", "000000000000", "batch")
        .expect("c1");
    let c1_dup = gh
        .create_commit("paiml/forjar", "000000000000", "batch")
        .expect("c1d");
    assert_ne!(c1, c1_dup, "unique commit counter prevents SHA collision");
    let c2 = gh
        .create_commit("paiml/forjar", &c1, "batch-2")
        .expect("c2");
    // No-op fast-forward (same SHA) succeeds without emitting a phantom push event
    gh.fast_forward_ref(
        "app-secret-tok",
        "paiml/forjar",
        "main",
        "000000000000",
        "000000000000",
    )
    .expect("noop ff");
    assert!(gh.events().is_empty());
    // Multi-commit descendant fast-forward succeeds and emits one push event
    gh.fast_forward_ref(
        "app-secret-tok",
        "paiml/forjar",
        "main",
        "000000000000",
        &c2,
    )
    .expect("ff");
    assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), c2);
    assert_eq!(gh.events().len(), 1);
    assert_eq!(
        (
            gh.events()[0].kind.as_str(),
            gh.events()[0].actor.as_str(),
            gh.events()[0].subject.as_str()
        ),
        ("push", "merge-app", format!("main:{c2}").as_str())
    );
    // Divergent sibling commit rejected as NonFastForward
    assert!(matches!(
        gh.fast_forward_ref("app-secret-tok", "paiml/forjar", "main", &c2, &c1_dup),
        Err(E::NonFastForward { .. })
    ));
}

#[test]
fn model_github_prs_events_checks_and_error_paths() {
    let mut gh = ModelGitHub::new("tok").expect("gh");
    gh.init_repo("paiml/forjar", "main", "0000").expect("init");
    let c1 = gh.create_commit("paiml/forjar", "0000", "p1").expect("c1");
    let p1 = gh
        .open_pr("paiml/forjar", "pr1", &c1, "main", Some("#1579"))
        .expect("p1");
    let p2 = gh
        .open_pr("paiml/forjar", "pr2", &c1, "main", None)
        .expect("p2");
    assert_eq!((p1, p2), (1, 2));
    gh.add_label("paiml/forjar", p1, "hotfix", "arbiter-cop")
        .expect("l1");
    gh.add_label("paiml/forjar", p1, "hotfix", "arbiter-cop")
        .expect("dup noop");
    assert!(gh
        .get_pr("paiml/forjar", p1)
        .expect("g")
        .labels
        .contains("hotfix"));
    gh.set_check("paiml/forjar", &c1, "gate", C::Pending)
        .expect("pend");
    gh.set_check("paiml/forjar", &c1, "gate", C::Success)
        .expect("ok");
    assert_eq!(gh.get_check("paiml/forjar", &c1, "gate"), Some(C::Success));
    assert_eq!(gh.get_check("paiml/forjar", &c1, "other"), None);
    let kinds: Vec<&str> = gh.events().iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "pull_request.opened",
            "pull_request.opened",
            "pull_request.labeled",
            "check_run.created",
            "check_run.completed"
        ]
    );
    assert_eq!(gh.events()[2].actor, "arbiter-cop");
    assert_eq!(gh.events()[4].seq, 5);
    assert!(matches!(gh.get_pr("missing", 1), Err(E::RepoNotFound(_))));
    assert!(matches!(
        gh.get_pr("paiml/forjar", 99),
        Err(E::PrNotFound(99))
    ));
    assert!(matches!(
        gh.get_ref("paiml/forjar", "nope"),
        Err(E::RefNotFound(_))
    ));
    assert!(matches!(
        gh.create_commit("paiml/forjar", "nope", "x"),
        Err(E::CommitNotFound(_))
    ));
    assert!(matches!(
        gh.open_pr("paiml/forjar", "x", &c1, "nope", None),
        Err(E::RefNotFound(_))
    ));
    assert!(matches!(
        gh.open_pr("paiml/forjar", "x", "bad", "main", None),
        Err(E::CommitNotFound(_))
    ));
    assert!(matches!(
        gh.set_check("paiml/forjar", "bad", "g", C::Failure),
        Err(E::CommitNotFound(_))
    ));
    assert!(matches!(
        gh.fast_forward_ref("bad", "paiml/forjar", "main", "0000", &c1),
        Err(E::Unauthorized(_))
    ));
    assert!(matches!(
        gh.fast_forward_ref("tok", "paiml/forjar", "main", "stale", &c1),
        Err(E::CasMismatch { .. })
    ));
    assert!(matches!(
        gh.fast_forward_ref("tok", "paiml/forjar", "main", "0000", "missing"),
        Err(E::CommitNotFound(_))
    ));
    let cyc = BTreeMap::from([
        (
            "a".into(),
            ModelCommit {
                sha: "a".into(),
                parent: Some("b".into()),
                merge_parent: None,
                message: String::new(),
            },
        ),
        (
            "b".into(),
            ModelCommit {
                sha: "b".into(),
                parent: Some("a".into()),
                merge_parent: None,
                message: String::new(),
            },
        ),
    ]);
    assert!(is_descendant(&cyc, "a", "a") && !is_descendant(&cyc, "root", "a"));
    let errs = [
        E::Unauthorized("a".into()),
        E::RepoNotFound("b".into()),
        E::RefNotFound("c".into()),
        E::CommitNotFound("d".into()),
        E::PrNotFound(1),
        E::PrNotOpen {
            pr: 1,
            state: PrState::Merged,
        },
        E::RefExists("main".into()),
        E::CasMismatch {
            reference: "m".into(),
            expected: "a".into(),
            actual: "b".into(),
        },
        E::NonFastForward {
            reference: "m".into(),
            parent: "a".into(),
            target: "b".into(),
        },
        E::InvalidInput("e".into()),
    ];
    assert!(errs.iter().all(|e| !e.to_string().is_empty()));
}

#[test]
fn model_github_error_arms_for_branch_head_close_and_retarget() {
    let mut gh = ModelGitHub::new("app-secret-tok").expect("gh");
    assert!(matches!(
        gh.create_branch("app-secret-tok", "nope/none", "b", "x"),
        Err(E::RepoNotFound(_))
    ));
    gh.init_repo("paiml/forjar", "main", "base0").expect("init");
    assert!(matches!(
        gh.create_branch("app-secret-tok", "paiml/forjar", "b", "missing"),
        Err(E::CommitNotFound(_))
    ));
    assert!(matches!(
        gh.update_pr_head("nope/none", 1, "base0"),
        Err(E::RepoNotFound(_))
    ));
    assert!(matches!(
        gh.update_pr_head("paiml/forjar", 1, "missing"),
        Err(E::CommitNotFound(_))
    ));
    assert!(matches!(
        gh.update_pr_head("paiml/forjar", 9, "base0"),
        Err(E::PrNotFound(9))
    ));
    assert!(matches!(
        gh.close_pr("nope/none", 1),
        Err(E::RepoNotFound(_))
    ));
    assert!(matches!(
        gh.close_pr("paiml/forjar", 9),
        Err(E::PrNotFound(9))
    ));
    assert!(matches!(
        gh.retarget_pr("nope/none", 1, "main"),
        Err(E::RepoNotFound(_))
    ));
    let c1 = gh
        .create_commit("paiml/forjar", "base0", "pr1")
        .expect("c1");
    let pr = gh
        .open_pr("paiml/forjar", "PR", &c1, "main", None)
        .expect("pr");
    assert!(matches!(
        gh.retarget_pr("paiml/forjar", pr, "release"),
        Err(E::RefNotFound(_))
    ));
    assert!(matches!(
        gh.retarget_pr("paiml/forjar", 9, "main"),
        Err(E::PrNotFound(9))
    ));
    assert!(matches!(
        gh.get_commit("paiml/forjar", "missing"),
        Err(E::CommitNotFound(_))
    ));
    assert!(matches!(
        gh.get_commit("nope/none", "base0"),
        Err(E::RepoNotFound(_))
    ));
    assert_eq!(
        gh.get_commit("paiml/forjar", &c1)
            .expect("c")
            .parent
            .as_deref(),
        Some("base0")
    );
}

/// A repo with one open PR, a second commit (returned) and a `release` branch.
fn one_open_pr() -> (ModelGitHub, u64, String) {
    let mut gh = ModelGitHub::new("tok").expect("gh");
    gh.init_repo("paiml/forjar", "main", "base0").expect("init");
    let c1 = gh.create_commit("paiml/forjar", "base0", "v1").expect("c1");
    let c2 = gh.create_commit("paiml/forjar", "base0", "v2").expect("c2");
    gh.create_branch("tok", "paiml/forjar", "release", "base0")
        .expect("release");
    let pr = gh
        .open_pr("paiml/forjar", "PR", &c1, "main", None)
        .expect("pr");
    (gh, pr, c2)
}

#[test]
fn model_github_create_branch_never_moves_an_existing_ref() {
    let (mut gh, _, c2) = one_open_pr();
    for branch in ["main", "release"] {
        assert_eq!(
            gh.create_branch("tok", "paiml/forjar", branch, &c2),
            Err(E::RefExists(branch.into()))
        );
        assert_eq!(gh.get_ref("paiml/forjar", branch).expect("ref"), "base0");
    }
}

#[test]
fn model_github_closed_and_merged_prs_reject_head_close_and_retarget() {
    for state in [PrState::Closed, PrState::Merged] {
        let (mut gh, pr, c2) = one_open_pr();
        // Set each terminal state directly so both are tested the same way.
        let st = gh.repos.get_mut("paiml/forjar").expect("repo");
        st.prs.get_mut(&pr).expect("pr").state = state;
        let before = gh.get_pr("paiml/forjar", pr).expect("pr").clone();
        let events = gh.events().len();
        let refused = Err(E::PrNotOpen { pr, state });
        assert_eq!(gh.update_pr_head("paiml/forjar", pr, &c2), refused);
        assert_eq!(gh.close_pr("paiml/forjar", pr), refused);
        assert_eq!(gh.retarget_pr("paiml/forjar", pr, "release"), refused);
        assert_eq!(gh.get_pr("paiml/forjar", pr).expect("pr"), &before);
        assert_eq!(gh.events().len(), events);
    }
}

#[test]
fn model_github_head_retarget_and_close_emit_their_events() {
    let (mut gh, pr, c2) = one_open_pr();
    let opened = gh.events().len();
    gh.update_pr_head("paiml/forjar", pr, &c2).expect("head");
    gh.retarget_pr("paiml/forjar", pr, "release").expect("base");
    gh.close_pr("paiml/forjar", pr).expect("close");
    let got: Vec<_> = gh.events()[opened..]
        .iter()
        .map(|e| {
            (
                e.repo.as_str(),
                e.kind.as_str(),
                e.actor.as_str(),
                e.subject.clone(),
            )
        })
        .collect();
    let want = [
        ("pull_request.synchronize", format!("#{pr}:{c2}")),
        ("pull_request.edited", format!("#{pr}:release")),
        ("pull_request.closed", format!("#{pr}")),
    ]
    .map(|(kind, subject)| ("paiml/forjar", kind, "author", subject));
    assert_eq!(got, want);
}

#[test]
fn model_github_create_branch_needs_the_app_token_and_emits_create() {
    let (mut gh, _, c2) = one_open_pr();
    assert!(matches!(
        gh.create_branch("wrong", "paiml/forjar", "feature", &c2),
        Err(E::Unauthorized(_))
    ));
    assert!(gh.get_ref("paiml/forjar", "feature").is_err());
    gh.create_branch("tok", "paiml/forjar", "feature", &c2)
        .expect("branch");
    let ev = gh.events().last().expect("event");
    assert_eq!(
        (ev.kind.as_str(), ev.actor.as_str(), ev.subject.clone()),
        ("create", "merge-app", format!("feature:{c2}"))
    );
}

#[test]
fn model_github_merge_commit_has_two_parents_and_is_content_addressed() {
    let (mut gh, _, c2) = one_open_pr();
    let c1 = gh.get_pr("paiml/forjar", 1).expect("pr").head_sha.clone();
    let m = gh
        .create_merge_commit("paiml/forjar", &c1, &c2, "m")
        .expect("m");
    let again = gh
        .create_merge_commit("paiml/forjar", &c1, &c2, "m")
        .expect("again");
    let flipped = gh
        .create_merge_commit("paiml/forjar", &c2, &c1, "m")
        .expect("flipped");
    assert_eq!(m, again);
    assert_ne!(m, flipped);
    let mc = gh.get_commit("paiml/forjar", &m).expect("c");
    assert_eq!(
        (mc.parent.as_deref(), mc.merge_parent.as_deref()),
        (Some(c1.as_str()), Some(c2.as_str()))
    );
    // Ancestry follows the merged parent, so main may fast-forward over a merge.
    let st = &gh.repos["paiml/forjar"];
    assert!(is_descendant(&st.commits, &c2, &m));
    assert!(!is_descendant(&st.commits, &m, &c2));
    assert!(matches!(
        gh.create_merge_commit("nope/none", &c1, &c2, "m"),
        Err(E::RepoNotFound(_))
    ));
    assert!(matches!(
        gh.create_merge_commit("paiml/forjar", "missing", &c2, "m"),
        Err(E::CommitNotFound(_))
    ));
    assert!(matches!(
        gh.create_merge_commit("paiml/forjar", &c1, "missing", "m"),
        Err(E::CommitNotFound(_))
    ));
    assert!(matches!(
        gh.create_merge_commit("paiml/forjar", &c1, &c1, "m"),
        Err(E::InvalidInput(_))
    ));
}

#[test]
fn model_github_merging_fast_forward_refuses_any_pr_not_in_the_pushed_commit() {
    let (mut gh, pr, c2) = one_open_pr();
    let c1 = gh.get_pr("paiml/forjar", pr).expect("pr").head_sha.clone();
    let m = gh
        .create_merge_commit("paiml/forjar", "base0", &c1, "m")
        .expect("m");
    let pr2 = gh
        .open_pr("paiml/forjar", "not merged", &c2, "main", None)
        .expect("pr2");
    let pr3 = gh
        .open_pr("paiml/forjar", "other base", &c1, "release", None)
        .expect("pr3");
    let cas = CasUpdate {
        reference: "main",
        expected_parent: "base0",
        new_sha: &m,
    };
    let ff = |gh: &mut ModelGitHub, tok: &str, prs: &[u64]| {
        gh.fast_forward_merging_prs(tok, "paiml/forjar", &cas, prs)
    };
    let before = gh.clone();
    let events = gh.events().len();
    assert!(matches!(ff(&mut gh, "bad", &[pr]), Err(E::Unauthorized(_))));
    assert!(matches!(
        ff(&mut gh, "tok", &[pr2]),
        Err(E::InvalidInput(_))
    ));
    assert!(matches!(
        ff(&mut gh, "tok", &[pr3]),
        Err(E::InvalidInput(_))
    ));
    assert!(matches!(
        ff(&mut gh, "tok", &[pr, pr]),
        Err(E::InvalidInput(_))
    ));
    assert!(matches!(ff(&mut gh, "tok", &[99]), Err(E::PrNotFound(99))));
    assert!(matches!(
        gh.fast_forward_merging_prs("tok", "nope/none", &cas, &[pr]),
        Err(E::RepoNotFound(_))
    ));
    // A lost CAS race leaves every PR open: the merge marks only follow a moved ref.
    let stale = CasUpdate {
        expected_parent: "stale",
        ..cas
    };
    assert!(matches!(
        gh.fast_forward_merging_prs("tok", "paiml/forjar", &stale, &[pr]),
        Err(E::CasMismatch { .. })
    ));
    gh.close_pr("paiml/forjar", pr2).expect("close");
    assert!(matches!(
        ff(&mut gh, "tok", &[pr2]),
        Err(E::PrNotOpen {
            state: PrState::Closed,
            ..
        })
    ));
    assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), "base0");
    assert_eq!(
        gh.get_pr("paiml/forjar", pr),
        before.get_pr("paiml/forjar", pr)
    );
    assert_eq!(gh.events().len(), events + 1, "only the close_pr event");
    ff(&mut gh, "tok", &[pr]).expect("merge");
    assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), m);
    let st = gh.get_pr("paiml/forjar", pr).expect("pr").state;
    assert_eq!(st, PrState::Merged);
}

#[test]
fn model_github_structs_deny_unknown_fields() {
    fn assert_strict<
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    >(
        item: &T,
        extra_key: &str,
    ) {
        let val = serde_json::to_value(item).expect("serialize");
        assert_eq!(
            serde_json::from_value::<T>(val.clone()).expect("roundtrip"),
            *item
        );
        let mut bad = val;
        bad[extra_key] = serde_json::json!(true);
        assert!(serde_json::from_value::<T>(bad)
            .unwrap_err()
            .to_string()
            .contains(extra_key));
    }

    let mut gh = ModelGitHub::new("tok").expect("gh");
    gh.init_repo("paiml/forjar", "main", "base0").expect("repo");
    let sha = gh.create_commit("paiml/forjar", "base0", "m").expect("c");
    let pr_num = gh
        .open_pr("paiml/forjar", "t", &sha, "main", None)
        .expect("pr");
    assert_strict(
        gh.get_commit("paiml/forjar", &sha).expect("commit"),
        "extra_commit",
    );
    assert_strict(gh.get_pr("paiml/forjar", pr_num).expect("pr"), "extra_pr");
    assert_strict(&gh.events()[0], "extra_event");
}
