//! `action` kind: the refusal message, one per guard reason (#2025).

use super::action_guard::Refusal;
use super::action_refusal::refusal_message;
use super::gate_run::Outcome;

fn blocked(gate: &str, outcome: Outcome) -> Refusal {
    Refusal::Blocked {
        gate: gate.into(),
        outcome,
    }
}

fn verdict_printed() -> Refusal {
    Refusal::VerdictPrinted {
        line: "GATE g1 PASS predicate=p left=a op=eq right=b".into(),
    }
}

#[test]
fn no_gate_message_names_the_action_and_the_reason() {
    let m = refusal_message("build-app", &Refusal::NoGate);
    assert!(m.contains("build-app"), "{m}");
    assert!(m.contains("no gate"), "{m}");
}

#[test]
fn blocked_by_a_fail_names_the_gate_and_says_fail() {
    let m = refusal_message("publish-app", &blocked("lint-clean", Outcome::Fail));
    assert!(m.contains("publish-app"), "{m}");
    assert!(m.contains("lint-clean"), "{m}");
    assert!(m.contains("FAIL"), "{m}");
    assert!(!m.contains("UNMEASURED"), "{m}");
}

#[test]
fn blocked_by_an_unmeasured_gate_names_the_gate_and_says_unmeasured() {
    let m = refusal_message("publish-app", &blocked("lint-clean", Outcome::Unmeasured));
    assert!(m.contains("publish-app"), "{m}");
    assert!(m.contains("lint-clean"), "{m}");
    assert!(m.contains("UNMEASURED"), "{m}");
    assert!(!m.contains("FAIL"), "{m}");
}

#[test]
fn blocked_by_a_pass_still_names_the_gate_and_says_pass() {
    // The guard never refuses on a PASS, but the message is total over Outcome.
    let m = refusal_message("publish-app", &blocked("lint-clean", Outcome::Pass));
    assert!(m.contains("lint-clean"), "{m}");
    assert!(m.contains("PASS"), "{m}");
}

#[test]
fn verdict_printed_names_the_action_and_the_reason() {
    let m = refusal_message("deploy-app", &verdict_printed());
    assert!(m.contains("deploy-app"), "{m}");
    assert!(m.contains("verdict line"), "{m}");
}

#[test]
fn drift_names_the_action_and_the_reason() {
    let m = refusal_message("deploy-app", &Refusal::Drift);
    assert!(m.contains("deploy-app"), "{m}");
    assert!(m.contains("drift"), "{m}");
}

#[test]
fn action_id_with_spaces_and_quotes_is_printed_as_given() {
    let id = "build the \"app\" 'now'";
    let reasons = [
        Refusal::NoGate,
        blocked("g1", Outcome::Fail),
        verdict_printed(),
        Refusal::Drift,
    ];
    for r in &reasons {
        let m = refusal_message(id, r);
        assert!(m.contains(id), "{m}");
    }
}

#[test]
fn an_empty_action_id_does_not_panic() {
    let m = refusal_message("", &Refusal::Drift);
    assert!(m.contains("drift"), "{m}");
}
