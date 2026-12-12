//! Tests for the `depends_on` gate check: a dependent blocks unless its gates PASS.

use std::collections::{BTreeMap, BTreeSet};

use super::gate_depends::first_blocking_gate;
use crate::core::gate_run::Outcome;

/// Runs the check on owned inputs: `names` are the deps, in order.
fn blocking(names: &[&str], gates: &[&str], verdicts: &[(&str, Outcome)]) -> Option<String> {
    let deps: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    let gates: BTreeSet<&str> = gates.iter().copied().collect();
    let verdicts: BTreeMap<&str, Outcome> = verdicts.iter().copied().collect();
    first_blocking_gate(&deps, &gates, &verdicts).map(str::to_string)
}

#[test]
fn no_dependencies_block_nothing() {
    assert_eq!(blocking(&[], &[], &[]), None);
}

#[test]
fn a_passing_gate_does_not_block() {
    assert_eq!(blocking(&["a"], &["a"], &[("a", Outcome::Pass)]), None);
}

#[test]
fn a_failing_gate_blocks() {
    let v = [("a", Outcome::Fail)];
    assert_eq!(blocking(&["a"], &["a"], &v).as_deref(), Some("a"));
}

#[test]
fn an_unmeasured_gate_blocks() {
    let v = [("a", Outcome::Unmeasured)];
    assert_eq!(blocking(&["a"], &["a"], &v).as_deref(), Some("a"));
}

#[test]
fn a_gate_with_no_verdict_blocks() {
    assert_eq!(blocking(&["a"], &["a"], &[]).as_deref(), Some("a"));
}

#[test]
fn a_dependency_that_is_not_a_gate_is_ignored() {
    let v = [("a", Outcome::Fail)];
    assert_eq!(blocking(&["x", "a"], &["a"], &v).as_deref(), Some("a"));
}

#[test]
fn the_first_non_passing_gate_in_order_is_reported() {
    let v = [("a", Outcome::Pass), ("b", Outcome::Fail)];
    assert_eq!(blocking(&["a", "b"], &["a", "b"], &v).as_deref(), Some("b"));
}

#[test]
fn a_dependency_not_declared_as_a_gate_never_blocks() {
    assert_eq!(blocking(&["a"], &[], &[]), None);
}

#[test]
fn the_first_of_several_failing_gates_wins() {
    let v = [("a", Outcome::Fail), ("b", Outcome::Fail)];
    assert_eq!(blocking(&["a", "b"], &["a", "b"], &v).as_deref(), Some("a"));
}
