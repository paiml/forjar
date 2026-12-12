//! Planted faults for the verify-proof pipeline (forjar#2088).

use super::gate_proof::{Bundle, Case, Current, EXPECTED};
use super::gate_run::Outcome;
use super::gate_token::Claims;
use super::gate_verify::{verify, Pins};
use std::collections::BTreeMap;

const GATE: &str = "lint";
const REPO: &str = "paiml/forjar";
const WORKFLOW: &str = "gate-sign.yml";
const DEFAULT_REF: &str = "refs/heads/main";

fn bundle() -> Bundle {
    let tools = BTreeMap::from([("forjar".to_string(), "t1".to_string())]);
    Bundle {
        gate: GATE.into(),
        predicate: "lint-clean".into(),
        contract_commit: "c1".into(),
        script_hash: "s1".into(),
        falsifier_target_hash: "f1".into(),
        falsifier_diff: "--- a\n+++ b".into(),
        green_log: "green".into(),
        red_log: "FAIL predicate=lint-clean".into(),
        tools,
        cases: EXPECTED.into_iter().collect(),
    }
}

fn now(b: &Bundle) -> Current {
    Current {
        contract_commit: b.contract_commit.clone(),
        script_hash: b.script_hash.clone(),
        falsifier_target_hash: b.falsifier_target_hash.clone(),
        tools: b.tools.clone(),
    }
}

fn token(digest: &str) -> Claims {
    Claims {
        audience: digest.into(),
        repository: REPO.into(),
        workflow: WORKFLOW.into(),
        git_ref: DEFAULT_REF.into(),
    }
}

fn pins() -> Pins<'static> {
    Pins {
        repository: REPO,
        workflow: WORKFLOW,
        default_ref: DEFAULT_REF,
    }
}

/// Runs `verify` on `b` with `tok`, against `gate`, and returns the refusal message.
fn refused(b: &Bundle, tok: Option<&Claims>, gate: &str, n: &Current) -> String {
    verify(b, tok, &pins(), gate, n)
        .expect_err("expected a refusal")
        .message()
        .to_string()
}

#[test]
fn signed_fresh_bundle_passes() {
    let b = bundle();
    let tok = token(&b.digest());
    assert!(verify(&b, Some(&tok), &pins(), GATE, &now(&b)).is_ok());
}

#[test]
fn unsigned_bundle_is_refused() {
    let b = bundle();
    let msg = refused(&b, None, GATE, &now(&b));
    assert!(msg.contains("unsigned"), "{msg}");
}

#[test]
fn token_from_another_workflow_is_refused() {
    let b = bundle();
    let mut tok = token(&b.digest());
    tok.workflow = "other.yml".into();
    assert!(refused(&b, Some(&tok), GATE, &now(&b)).contains("workflow"));
}

#[test]
fn token_from_a_non_default_ref_is_refused() {
    let b = bundle();
    let mut tok = token(&b.digest());
    tok.git_ref = "refs/heads/feature".into();
    assert!(refused(&b, Some(&tok), GATE, &now(&b)).contains("default branch"));
}

#[test]
fn token_from_another_repository_is_refused() {
    let b = bundle();
    let mut tok = token(&b.digest());
    tok.repository = "paiml/other".into();
    assert!(refused(&b, Some(&tok), GATE, &now(&b)).contains("repository"));
}

#[test]
fn token_with_audience_not_the_digest_is_refused() {
    let b = bundle();
    let tok = token("not-the-digest");
    assert!(refused(&b, Some(&tok), GATE, &now(&b)).contains("audience"));
}

#[test]
fn changed_bundle_byte_voids_the_token() {
    let signed = bundle();
    let tok = token(&signed.digest());
    let mut edited = bundle();
    edited.green_log.push('!');
    assert!(refused(&edited, Some(&tok), GATE, &now(&edited)).contains("audience"));
}

#[test]
fn changed_tool_digest_is_stale() {
    let b = bundle();
    let tok = token(&b.digest());
    let mut n = now(&b);
    n.tools.insert("forjar".into(), "t2".into());
    assert!(refused(&b, Some(&tok), GATE, &n).contains("tool forjar changed"));
}

#[test]
fn changed_falsifier_target_is_stale() {
    let b = bundle();
    let tok = token(&b.digest());
    let mut n = now(&b);
    n.falsifier_target_hash = "f2".into();
    assert!(refused(&b, Some(&tok), GATE, &n).contains("falsifier_target_hash changed"));
}

#[test]
fn bundle_for_another_gate_is_refused() {
    let b = bundle();
    let tok = token(&b.digest());
    assert!(refused(&b, Some(&tok), "other-gate", &now(&b)).contains("expected gate"));
}

#[test]
fn unproven_case_is_refused() {
    let mut b = bundle();
    b.cases.remove(&Case::Falsifier);
    let tok = token(&b.digest());
    assert!(refused(&b, Some(&tok), GATE, &now(&b)).contains("falsifier case is not proven"));
}

#[test]
fn wrong_case_outcome_is_refused() {
    let mut b = bundle();
    b.cases.insert(Case::Unmeasured, Outcome::Pass);
    let tok = token(&b.digest());
    assert!(refused(&b, Some(&tok), GATE, &now(&b)).contains("unmeasured case"));
}
