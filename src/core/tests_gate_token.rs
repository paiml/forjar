//! Tests for the signing token claim check (forjar#1993).

use super::gate_token::{check_claims, check_signed, Claims, Expect};

fn run(aud: &str, repo: &str, wf: &str, git_ref: &str) -> Result<(), String> {
    let claims = Claims {
        audience: aud.into(),
        repository: repo.into(),
        workflow: wf.into(),
        git_ref: git_ref.into(),
    };
    let expect = Expect {
        digest: "abc",
        repository: "paiml/forjar",
        workflow: "gate-sign.yml",
        default_ref: "refs/heads/main",
    };
    check_claims(&claims, &expect).map_err(|e| e.to_string())
}

/// Good claims with field `at` (0 audience, 1 repository, 2 workflow, 3 ref)
/// replaced by `value`. Returns the error text.
fn fault(at: usize, value: &str) -> String {
    let mut c = ["abc", "paiml/forjar", "gate-sign.yml", "refs/heads/main"];
    c[at] = value;
    run(c[0], c[1], c[2], c[3]).unwrap_err()
}

#[test]
fn all_four_claims_equal_is_ok() {
    assert!(run("abc", "paiml/forjar", "gate-sign.yml", "refs/heads/main").is_ok());
}

#[test]
fn each_single_fault_names_its_claim() {
    assert!(fault(0, "zz").contains("audience"));
    assert!(fault(1, "other/repo").contains("repository"));
    assert!(fault(2, "other.yml").contains("workflow"));
    assert!(fault(3, "refs/heads/topic").contains("ref"));
}

#[test]
fn first_mismatch_in_order_wins() {
    let err = run("zz", "paiml/forjar", "gate-sign.yml", "refs/heads/topic").unwrap_err();
    assert!(err.contains("audience"), "{err}");
}

#[test]
fn case_or_trailing_space_is_a_mismatch() {
    assert!(fault(0, "ABC").contains("audience"));
    assert!(fault(0, "abc ").contains("audience"));
    assert!(fault(1, "Paiml/forjar").contains("repository"));
    assert!(fault(2, "gate-sign.yml ").contains("workflow"));
    assert!(fault(3, "refs/heads/Main").contains("ref"));
}

fn expect() -> Expect<'static> {
    Expect {
        digest: "abc",
        repository: "paiml/forjar",
        workflow: "gate-sign.yml",
        default_ref: "refs/heads/main",
    }
}

#[test]
fn missing_signing_token_is_refused_as_unsigned_before_any_claim() {
    let err = check_signed(None, &expect()).unwrap_err().to_string();
    assert!(err.contains("unsigned"), "{err}");
    assert!(err.contains("signing token"), "{err}");
}

#[test]
fn present_signing_token_still_compares_its_claims() {
    let good = Claims {
        audience: "abc".into(),
        repository: "paiml/forjar".into(),
        workflow: "gate-sign.yml".into(),
        git_ref: "refs/heads/main".into(),
    };
    assert!(check_signed(Some(&good), &expect()).is_ok());
    let bad = Claims {
        audience: "zz".into(),
        ..good
    };
    let err = check_signed(Some(&bad), &expect()).unwrap_err().to_string();
    assert!(err.contains("audience"), "{err}");
    assert!(!err.contains("unsigned"), "{err}");
}
