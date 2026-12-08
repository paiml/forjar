use super::{BatchBuilderError as E, *};
use crate::core::neutral::model_github::ModelCommit;

fn setup() -> (ModelGitHub, Vec<u64>) {
    let mut gh = ModelGitHub::new("tok-merge-app").expect("gh");
    gh.init_repo("paiml/forjar", "main", "base0").expect("init");
    let c1 = gh
        .create_commit("paiml/forjar", "base0", "pr1")
        .expect("c1");
    let c2 = gh
        .create_commit("paiml/forjar", "base0", "pr2")
        .expect("c2");
    let p1 = gh
        .open_pr("paiml/forjar", "PR 1", &c1, "main", Some("PMAT-1579"))
        .expect("p1");
    let p2 = gh
        .open_pr("paiml/forjar", "PR 2", &c2, "main", Some("PMAT-1579"))
        .expect("p2");
    (gh, vec![p1, p2])
}

#[test]
fn c14_tested_sha_equals_pushed_sha_and_order_is_deterministic() {
    let (mut gh, prs) = setup();
    let batch = build_batch_commit(&mut gh, "paiml/forjar", "main", &prs).expect("batch");
    assert_eq!(batch.pr_numbers, prs);
    let swapped =
        build_batch_commit(&mut gh, "paiml/forjar", "main", &[prs[1], prs[0]]).expect("swap");
    assert_ne!(batch.batch_sha, swapped.batch_sha);

    gh.set_check(
        "paiml/forjar",
        &batch.batch_sha,
        "ci/gate",
        CheckConclusion::Success,
    )
    .expect("chk1");
    gh.set_check(
        "paiml/forjar",
        &batch.batch_sha,
        "gate",
        CheckConclusion::Success,
    )
    .expect("chk2");
    let pushed = verify_and_fast_forward(
        &mut gh,
        "tok-merge-app",
        &batch,
        &batch.batch_sha,
        &["ci/gate", "gate"],
    )
    .expect("ff");
    assert_eq!(pushed, batch.batch_sha);
    assert_eq!(
        gh.get_ref("paiml/forjar", "main").expect("ref"),
        batch.batch_sha
    );
}

#[test]
fn c18_rejects_head_moved_closed_retargeted_and_forged_batch_without_moving_ref() {
    let (mut gh, prs) = setup();
    let batch = build_batch_commit(&mut gh, "paiml/forjar", "main", &prs).expect("batch");
    gh.set_check(
        "paiml/forjar",
        &batch.batch_sha,
        "ci/gate",
        CheckConclusion::Success,
    )
    .expect("chk");

    // Forged/deserialized batch with missing pr_head_shas entry is rejected
    let mut forged = batch.clone();
    forged.pr_head_shas.clear();
    assert!(matches!(
        verify_and_fast_forward(
            &mut gh,
            "tok-merge-app",
            &forged,
            &batch.batch_sha,
            &["ci/gate"]
        ),
        Err(E::InconsistentBatch(_))
    ));
    assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), "base0");

    // C-18: head moved on PR 2 after batch build
    let mut gh_head = gh.clone();
    let c2_new = gh_head
        .create_commit("paiml/forjar", "base0", "pr2-v2")
        .expect("c2n");
    gh_head
        .update_pr_head("paiml/forjar", 2, &c2_new)
        .expect("upd");
    assert!(matches!(
        verify_and_fast_forward(
            &mut gh_head,
            "tok-merge-app",
            &batch,
            &batch.batch_sha,
            &["ci/gate"]
        ),
        Err(E::HeadMoved { pr: 2, .. })
    ));
    assert_eq!(
        gh_head.get_ref("paiml/forjar", "main").expect("ref"),
        "base0"
    );

    // C-18: PR 1 closed after batch build (and closed PR rejected at build time too)
    let mut gh_closed = gh.clone();
    gh_closed.close_pr("paiml/forjar", 1).expect("close");
    assert!(matches!(
        verify_and_fast_forward(
            &mut gh_closed,
            "tok-merge-app",
            &batch,
            &batch.batch_sha,
            &["ci/gate"]
        ),
        Err(E::PrNotOpen {
            pr: 1,
            state: PrState::Closed
        })
    ));
    assert!(matches!(
        build_batch_commit(&mut gh_closed, "paiml/forjar", "main", &[1]),
        Err(E::PrNotOpen {
            pr: 1,
            state: PrState::Closed
        })
    ));
    assert_eq!(
        gh_closed.get_ref("paiml/forjar", "main").expect("ref"),
        "base0"
    );

    // C-18: PR 2 retargeted to release branch after build (and wrong base rejected at build time)
    let mut gh_retarget = gh.clone();
    gh_retarget
        .create_branch("paiml/forjar", "release", "base0")
        .expect("branch");
    gh_retarget
        .retarget_pr("paiml/forjar", 2, "release")
        .expect("retarget");
    assert!(matches!(
        verify_and_fast_forward(
            &mut gh_retarget,
            "tok-merge-app",
            &batch,
            &batch.batch_sha,
            &["ci/gate"]
        ),
        Err(E::BaseRefMismatch { pr: 2, .. })
    ));
    assert_eq!(
        gh_retarget.get_ref("paiml/forjar", "main").expect("ref"),
        "base0"
    );
    assert_eq!(
        gh_retarget.get_ref("paiml/forjar", "release").expect("rel"),
        "base0"
    );
    assert!(matches!(
        build_batch_commit(&mut gh_retarget, "paiml/forjar", "main", &[2]),
        Err(E::BaseRefMismatch { pr: 2, .. })
    ));
    assert!(matches!(
        build_batch_commit(&mut gh_retarget, "paiml/forjar", "main", &[999]),
        Err(E::GitHub(ModelGitHubError::PrNotFound(999)))
    ));
}

#[test]
fn rejects_wrong_token_untested_sha_failed_check_cas_race_and_formats_errors() {
    let (mut gh, prs) = setup();
    assert_eq!(
        build_batch_commit(&mut gh, "paiml/forjar", "main", &[]),
        Err(E::EmptyBatch)
    );
    assert_eq!(
        build_batch_commit(&mut gh, "paiml/forjar", "main", &[1, 1]),
        Err(E::DuplicatePr(1))
    );
    let batch = build_batch_commit(&mut gh, "paiml/forjar", "main", &prs).expect("batch");
    assert_eq!(
        verify_and_fast_forward(&mut gh, "tok-merge-app", &batch, &batch.batch_sha, &[]),
        Err(E::NoRequiredChecks)
    );
    assert!(matches!(
        verify_and_fast_forward(&mut gh, "tok-merge-app", &batch, "other-sha", &["ci/gate"]),
        Err(E::TestedShaMismatch { .. })
    ));
    gh.set_check(
        "paiml/forjar",
        &batch.batch_sha,
        "ci/gate",
        CheckConclusion::Success,
    )
    .expect("c1");
    gh.set_check(
        "paiml/forjar",
        &batch.batch_sha,
        "gate",
        CheckConclusion::Failure,
    )
    .expect("c2");
    assert!(matches!(
        verify_and_fast_forward(
            &mut gh,
            "tok-merge-app",
            &batch,
            &batch.batch_sha,
            &["ci/gate", "gate"]
        ),
        Err(E::RequiredCheckNotGreen {
            conclusion: Some(CheckConclusion::Failure),
            ..
        })
    ));
    gh.set_check(
        "paiml/forjar",
        &batch.batch_sha,
        "gate",
        CheckConclusion::Success,
    )
    .expect("c2ok");
    assert!(matches!(
        verify_and_fast_forward(
            &mut gh,
            "wrong-token",
            &batch,
            &batch.batch_sha,
            &["ci/gate", "gate"]
        ),
        Err(E::GitHub(ModelGitHubError::Unauthorized(_)))
    ));
    assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), "base0");
    let race = gh
        .create_commit("paiml/forjar", "base0", "race")
        .expect("race");
    gh.fast_forward_ref("tok-merge-app", "paiml/forjar", "main", "base0", &race)
        .expect("race-ff");
    assert!(matches!(
        verify_and_fast_forward(
            &mut gh,
            "tok-merge-app",
            &batch,
            &batch.batch_sha,
            &["ci/gate", "gate"]
        ),
        Err(E::GitHub(ModelGitHubError::CasMismatch { .. }))
    ));
    assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), race);
    for err in [
        E::EmptyBatch,
        E::DuplicatePr(1),
        E::InconsistentBatch("x".into()),
        E::NoRequiredChecks,
        E::PrNotOpen {
            pr: 1,
            state: PrState::Closed,
        },
        E::BaseRefMismatch {
            pr: 1,
            expected: "main".into(),
            actual: "dev".into(),
        },
        E::HeadMoved {
            pr: 1,
            expected: "a".into(),
            actual: "b".into(),
        },
        E::RequiredCheckNotGreen {
            sha: "s".into(),
            check: "c".into(),
            conclusion: None,
        },
        E::TestedShaMismatch {
            batch_sha: "a".into(),
            tested_sha: "b".into(),
        },
        E::GitHub(ModelGitHubError::PrNotFound(1)),
    ] {
        assert!(!err.to_string().is_empty());
    }
}

#[test]
fn pr_set_is_rederived_from_chain_dropped_or_altered_record_is_rejected() {
    let (mut gh, prs) = setup();
    let batch = build_batch_commit(&mut gh, "paiml/forjar", "main", &prs).expect("batch");
    gh.set_check(
        "paiml/forjar",
        &batch.batch_sha,
        "ci/gate",
        CheckConclusion::Success,
    )
    .expect("chk");

    // Rehydrated record drops PR 2, but batch_sha was built from [1, 2]. PR 2 is still open
    // and at its batched head, so only the chain binding can reject this.
    let mut dropped = batch.clone();
    dropped.pr_numbers = vec![prs[0]];
    dropped.pr_head_shas.remove(&prs[1]);
    assert!(matches!(
        verify_and_fast_forward(
            &mut gh,
            "tok-merge-app",
            &dropped,
            &batch.batch_sha,
            &["ci/gate"]
        ),
        Err(E::InconsistentBatch(_))
    ));
    assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), "base0");

    // Declared head for PR 1 replaced by PR 2's head: chain says otherwise.
    let mut altered = batch.clone();
    let head2 = batch.pr_head_shas[&prs[1]].clone();
    altered.pr_head_shas.insert(prs[0], head2);
    assert!(matches!(
        verify_and_fast_forward(
            &mut gh,
            "tok-merge-app",
            &altered,
            &batch.batch_sha,
            &["ci/gate"]
        ),
        Err(E::InconsistentBatch(_))
    ));
    assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), "base0");

    // The honest record still fast-forwards.
    assert_eq!(
        verify_and_fast_forward(
            &mut gh,
            "tok-merge-app",
            &batch,
            &batch.batch_sha,
            &["ci/gate"]
        )
        .expect("ff"),
        batch.batch_sha
    );
}

/// Verify a record declaring exactly PR 1 whose chain tip is `tip`, with green checks, so
/// only the chain walk can refuse it. Returns the refusal text; `main` must not move.
fn chain_refusal(gh: &mut ModelGitHub, tip: &str) -> String {
    let head = gh.get_pr("paiml/forjar", 1).expect("pr").head_sha.clone();
    let batch = BatchCommit {
        repo: "paiml/forjar".into(),
        base_ref: "main".into(),
        base_sha: "base0".into(),
        pr_numbers: vec![1],
        pr_head_shas: BTreeMap::from([(1, head)]),
        batch_sha: tip.into(),
    };
    gh.set_check("paiml/forjar", tip, "ci/gate", CheckConclusion::Success)
        .expect("chk");
    let got = verify_and_fast_forward(gh, "tok-merge-app", &batch, tip, &["ci/gate"]);
    assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), "base0");
    match got {
        Err(E::InconsistentBatch(msg)) => msg,
        other => panic!("expected InconsistentBatch, got {other:?}"),
    }
}

#[test]
fn chain_with_a_non_batch_commit_or_another_base_ref_is_rejected() {
    let (mut gh, _) = setup();
    let head = gh.get_pr("paiml/forjar", 1).expect("pr").head_sha.clone();
    for message in [
        "wip: unrelated commit".to_string(),
        // Well formed, right PR and head, but built for a different base_ref.
        format!("mq-batch: merge #1 ({head}) into release"),
    ] {
        let tip = gh
            .create_commit("paiml/forjar", "base0", &message)
            .expect("tip");
        assert_eq!(
            chain_refusal(&mut gh, &tip),
            format!("commit {tip} is not a batch merge")
        );
    }
}

#[test]
fn chain_that_ends_before_reaching_base_is_rejected() {
    let (mut gh, _) = setup();
    let head = gh.get_pr("paiml/forjar", 1).expect("pr").head_sha.clone();
    // The public API cannot make a parentless batch commit, so plant one in the model.
    let st = gh.repos.get_mut("paiml/forjar").expect("repo");
    st.commits.insert(
        "rootless".into(),
        ModelCommit {
            sha: "rootless".into(),
            parent: None,
            message: format!("mq-batch: merge #1 ({head}) into main"),
        },
    );
    assert_eq!(
        chain_refusal(&mut gh, "rootless"),
        "chain from rootless does not reach base base0"
    );
}
