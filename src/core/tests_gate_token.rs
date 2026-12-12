//! Tests for the signing token claim check (forjar#1993).

use super::gate_token::{check_claims, Claims, Expect};

const DIGEST: &str = "abc";
const REPO: &str = "paiml/forjar";
const WORKFLOW: &str = "gate-sign.yml";
const REF: &str = "refs/heads/main";

fn run(aud: &str, repo: &str, wf: &str, git_ref: &str) -> Result<(), String> {
    let claims = Claims {
        audience: aud,
        repository: repo,
        workflow: wf,
        git_ref,
    };
    let expect = Expect {
        digest: DIGEST,
        repository: REPO,
        workflow: WORKFLOW,
        default_ref: REF,
    };
    check_claims(&claims, &expect).map_err(|e| e.to_string())
}

#[test]
fn all_four_claims_equal_is_ok() {
    assert_eq!(run("abc", REPO, WORKFLOW, REF), Ok(()));
}

#[test]
fn audience_mismatch_is_named() {
    let err = run("zz", REPO, WORKFLOW, REF).unwrap_err();
    assert_eq!(err, "token audience is not the bundle digest");
}

#[test]
fn repository_mismatch_is_named() {
    let err = run("abc", "other/repo", WORKFLOW, REF).unwrap_err();
    assert_eq!(err, "token repository is not the expected repository");
}

#[test]
fn workflow_mismatch_is_named() {
    let err = run("abc", REPO, "other.yml", REF).unwrap_err();
    assert_eq!(err, "token workflow is not the expected signing workflow");
}

#[test]
fn ref_mismatch_is_named() {
    let err = run("abc", REPO, WORKFLOW, "refs/heads/topic").unwrap_err();
    assert_eq!(err, "token ref is not the default branch");
}

#[test]
fn first_mismatch_in_order_wins() {
    let err = run("zz", REPO, WORKFLOW, "refs/heads/topic").unwrap_err();
    assert_eq!(err, "token audience is not the bundle digest");
}

#[test]
fn case_or_trailing_space_is_a_mismatch() {
    assert!(run("ABC", REPO, WORKFLOW, REF).is_err());
    assert!(run("abc ", REPO, WORKFLOW, REF).is_err());
    assert!(run("abc", "Paiml/forjar", WORKFLOW, REF).is_err());
    assert!(run("abc", REPO, "gate-sign.yml ", REF).is_err());
    assert!(run("abc", REPO, WORKFLOW, "refs/heads/Main").is_err());
}
