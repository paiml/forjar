//! `action` kind, slice 2: the guard decision (#1946).

use std::collections::{HashMap, HashSet};

use super::action_guard::{may_run, Refusal};
use super::gate_run::Outcome;

fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn gates(names: &[&str]) -> HashSet<String> {
    ids(names).into_iter().collect()
}

fn verdicts(pairs: &[(&str, Outcome)]) -> HashMap<String, Outcome> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

#[test]
fn all_gates_pass_lets_the_action_run() {
    let r = may_run(
        &ids(&["g1", "g2"]),
        &gates(&["g1", "g2"]),
        &verdicts(&[("g1", Outcome::Pass), ("g2", Outcome::Pass)]),
    );
    assert_eq!(r, Ok(()));
}

#[test]
fn a_failing_gate_blocks_the_action() {
    let r = may_run(
        &ids(&["g1"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Fail)]),
    );
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g1".into(),
            outcome: Outcome::Fail,
        })
    );
}

#[test]
fn an_unmeasured_gate_blocks_the_action() {
    let r = may_run(
        &ids(&["g1"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Unmeasured)]),
    );
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g1".into(),
            outcome: Outcome::Unmeasured,
        })
    );
}

#[test]
fn one_fail_among_passes_blocks_the_action() {
    let r = may_run(
        &ids(&["g1", "g2"]),
        &gates(&["g1", "g2"]),
        &verdicts(&[("g1", Outcome::Pass), ("g2", Outcome::Fail)]),
    );
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g2".into(),
            outcome: Outcome::Fail,
        })
    );
}

#[test]
fn an_action_with_no_dependencies_is_refused() {
    let r = may_run(&[], &gates(&["g1"]), &verdicts(&[("g1", Outcome::Pass)]));
    assert_eq!(r, Err(Refusal::NoGate));
}

#[test]
fn an_action_guarded_only_by_non_gates_is_refused() {
    let r = may_run(
        &ids(&["p"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Pass)]),
    );
    assert_eq!(r, Err(Refusal::NoGate));
}

#[test]
fn a_gate_with_no_recorded_verdict_reads_unmeasured_and_blocks() {
    let r = may_run(&ids(&["g1"]), &gates(&["g1"]), &verdicts(&[]));
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g1".into(),
            outcome: Outcome::Unmeasured,
        })
    );
}

#[test]
fn a_non_gate_dependency_without_a_verdict_is_ignored() {
    let r = may_run(
        &ids(&["p", "g1"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Pass)]),
    );
    assert_eq!(r, Ok(()));
}
