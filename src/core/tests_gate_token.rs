//! Tests for the signing token claim check (forjar#1993).

use super::gate_token::{check_claims, Claims, Expect};

fn run(aud: &str, repo: &str, wf: &str, git_ref: &str) -> Result<(), String> {
    let claims = Claims {
        audience: aud,
        repository: repo,
        workflow: wf,
        git_ref,
    };
    let expect = Expect {
        digest: "abc",
        repository: "paiml/forjar",
        workflow: "gate-sign.yml",
        default_ref: "refs/heads/main",
    };
    check_claims(&claims, &expect).map_err(|e| e.to_string())
}

#[test]
fn all_four_claims_equal_is_ok() {
    assert_eq!(
        run("abc", "paiml/forjar", "gate-sign.yml", "refs/heads/main"),
        Ok(())
    );
}

#[test]
fn audience_mismatch_is_named() {
    let err = run("zz", "paiml/forjar", "gate-sign.yml", "refs/heads/main");
    assert_eq!(err.unwrap_err(), "token audience is not the bundle digest");
}

#[test]
fn repository_mismatch_is_named() {
    let err = run("abc", "other/repo", "gate-sign.yml", "refs/heads/main");
    assert_eq!(
        err.unwrap_err(),
        "token repository is not the expected repository"
    );
}

#[test]
fn workflow_mismatch_is_named() {
    let err = run("abc", "paiml/forjar", "other.yml", "refs/heads/main");
    assert_eq!(
        err.unwrap_err(),
        "token workflow is not the expected signing workflow"
    );
}

#[test]
fn ref_mismatch_is_named() {
    let err = run("abc", "paiml/forjar", "gate-sign.yml", "refs/heads/topic");
    assert_eq!(err.unwrap_err(), "token ref is not the default branch");
}

#[test]
fn first_mismatch_in_order_wins() {
    let err = run("zz", "paiml/forjar", "gate-sign.yml", "refs/heads/topic");
    assert_eq!(err.unwrap_err(), "token audience is not the bundle digest");
}

#[test]
fn case_or_trailing_space_is_a_mismatch() {
    assert!(run("ABC", "paiml/forjar", "gate-sign.yml", "refs/heads/main").is_err());
    assert!(run("abc ", "paiml/forjar", "gate-sign.yml", "refs/heads/main").is_err());
    assert!(run("abc", "Paiml/forjar", "gate-sign.yml", "refs/heads/main").is_err());
    assert!(run("abc", "paiml/forjar", "gate-sign.yml ", "refs/heads/main").is_err());
    assert!(run("abc", "paiml/forjar", "gate-sign.yml", "refs/heads/Main").is_err());
}
