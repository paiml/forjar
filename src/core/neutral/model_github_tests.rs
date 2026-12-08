use super::{CheckConclusion as C, ModelGitHubError as E, *};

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
                message: String::new(),
            },
        ),
        (
            "b".into(),
            ModelCommit {
                sha: "b".into(),
                parent: Some("a".into()),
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
