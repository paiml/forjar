//! M04 chain binding: a record must be bound to `batch_sha` by commit parents, not by text.
use super::tests::setup;
use super::{BatchBuilderError as E, *};
use crate::core::neutral::model_github::ModelCommit;

const R: &str = "paiml/forjar";

fn head(gh: &ModelGitHub, pr: u64) -> String {
    gh.get_pr(R, pr).expect("pr").head_sha.clone()
}

/// Verify a record declaring `prs` (at their live heads) on `base0` with tip `tip` and green
/// checks, so only the chain walk can refuse it. Returns the refusal text; `main` must not
/// move and no PR may change state.
fn chain_refusal(gh: &mut ModelGitHub, prs: &[u64], tip: &str) -> String {
    let batch = BatchCommit {
        repo: R.into(),
        base_ref: "main".into(),
        base_sha: "base0".into(),
        pr_numbers: prs.to_vec(),
        pr_head_shas: prs.iter().map(|&p| (p, head(gh, p))).collect(),
        batch_sha: tip.into(),
    };
    gh.set_check(R, tip, "ci/gate", CheckConclusion::Success)
        .expect("chk");
    let got = verify_and_fast_forward(gh, "tok-merge-app", &batch, tip, &["ci/gate"]);
    assert_eq!(gh.get_ref(R, "main").expect("ref"), "base0");
    for pr in [1, 2] {
        assert_eq!(gh.get_pr(R, pr).expect("pr").state, PrState::Open);
    }
    match got {
        Err(E::InconsistentBatch(msg)) => msg,
        other => panic!("expected InconsistentBatch, got {other:?}"),
    }
}

#[test]
fn a_message_naming_a_head_that_is_not_a_parent_is_refused() {
    let (mut gh, _) = setup();
    let h1 = head(&gh, 1);
    // Canonical text, but a plain commit on base: head1 is nowhere in its history.
    let forged = gh
        .create_commit(R, "base0", &batch_message(1, &h1, "main"))
        .expect("forged");
    assert_eq!(
        chain_refusal(&mut gh, &[1], &forged),
        format!("commit {forged} does not merge PR #1 head {h1}")
    );
}

#[test]
fn a_real_merge_with_a_non_canonical_message_is_refused() {
    let (mut gh, _) = setup();
    let h1 = head(&gh, 1);
    for msg in [
        format!("mq-batch: merge #01 ({h1}) into main"),
        format!("mq-batch: merge #+1 ({h1}) into main"),
        format!("mq-batch: merge #1 ({h1}) into release"),
        "wip: unrelated merge".to_string(),
    ] {
        let tip = gh.create_merge_commit(R, "base0", &h1, &msg).expect("m");
        assert_eq!(
            chain_refusal(&mut gh, &[1], &tip),
            format!("commit {tip} is not the batch merge of PR #1 into main")
        );
    }
}

#[test]
fn reordered_over_declared_and_under_declared_records_are_refused() {
    let (mut gh, prs) = setup();
    let batch = build_batch_commit(&mut gh, R, "main", &prs).expect("batch");
    let tip = batch.batch_sha.as_str();
    let h1 = head(&gh, 1);
    // Reordered: the newest merge carries PR 2, the record says PR 1 is newest.
    assert_eq!(
        chain_refusal(&mut gh, &[2, 1], tip),
        format!("commit {tip} does not merge PR #1 head {h1}")
    );
    // Under-declared: the chain still has PR 1 below PR 2.
    let mid = gh.get_commit(R, tip).expect("c").parent.clone().expect("p");
    assert_eq!(
        chain_refusal(&mut gh, &[2], tip),
        format!("chain from {tip} reaches {mid} after the declared PRs, not base base0")
    );
    // Over-declared: a one-PR batch claimed as two.
    let one = build_batch_commit(&mut gh, R, "main", &[2]).expect("one");
    assert_eq!(
        chain_refusal(&mut gh, &[1, 2], &one.batch_sha),
        format!("commit base0 does not merge PR #1 head {h1}")
    );
}

#[test]
fn a_chain_on_another_base_or_without_a_first_parent_is_refused() {
    let (mut gh, _) = setup();
    let h1 = head(&gh, 1);
    let other = gh.create_commit(R, "base0", "elsewhere").expect("o");
    let msg = batch_message(1, &h1, "main");
    let tip = gh.create_merge_commit(R, &other, &h1, &msg).expect("m");
    assert_eq!(
        chain_refusal(&mut gh, &[1], &tip),
        format!("chain from {tip} reaches {other} after the declared PRs, not base base0")
    );
    // The public API cannot make a parentless merge, so plant one in the model.
    let st = gh.repos.get_mut(R).expect("repo");
    st.commits.insert(
        "rootless".into(),
        ModelCommit {
            sha: "rootless".into(),
            parent: None,
            merge_parent: Some(h1.clone()),
            message: msg,
        },
    );
    assert_eq!(
        chain_refusal(&mut gh, &[1], "rootless"),
        "commit rootless has no first parent"
    );
}
