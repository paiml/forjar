//! Tests for `action_decide` (forjar#2024): whether one action may run, from
//! the gates in its config.

use std::collections::HashMap;

use super::action_decide::decide;
use super::action_guard::Refusal;
use super::error::ErrorClass;
use super::gate_run::Outcome;
use crate::core::types::ForjarConfig;

/// Build a config whose `resources` is the given YAML flow mapping.
fn config(resources: &str) -> ForjarConfig {
    let yaml = format!("version: '1.0'\nname: test\nresources: {resources}");
    serde_yaml_ng::from_str(&yaml).unwrap()
}

fn verdicts(pairs: &[(&str, Outcome)]) -> HashMap<String, Outcome> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

const TWO_GATES: &str = "{g1: {type: gate, contract: c.yaml, script: s.sh}, \
g2: {type: gate, contract: c.yaml, script: s.sh}, \
a: {type: action, depends_on: [g1, g2]}}";

#[test]
fn all_gates_pass_lets_the_action_run() {
    let v = verdicts(&[("g1", Outcome::Pass), ("g2", Outcome::Pass)]);
    assert_eq!(decide(&config(TWO_GATES), "a", &v), Ok(Ok(())));
}

#[test]
fn a_failed_gate_refuses_the_action() {
    let v = verdicts(&[("g1", Outcome::Pass), ("g2", Outcome::Fail)]);
    assert_eq!(
        decide(&config(TWO_GATES), "a", &v),
        Ok(Err(Refusal::Blocked {
            gate: "g2".to_string(),
            outcome: Outcome::Fail,
        }))
    );
}

#[test]
fn an_unmeasured_gate_refuses_the_action() {
    let v = verdicts(&[("g1", Outcome::Unmeasured), ("g2", Outcome::Pass)]);
    assert_eq!(
        decide(&config(TWO_GATES), "a", &v),
        Ok(Err(Refusal::Blocked {
            gate: "g1".to_string(),
            outcome: Outcome::Unmeasured,
        }))
    );
}

#[test]
fn a_gate_with_no_verdict_reads_unmeasured() {
    let v = verdicts(&[("g1", Outcome::Pass)]);
    assert_eq!(
        decide(&config(TWO_GATES), "a", &v),
        Ok(Err(Refusal::Blocked {
            gate: "g2".to_string(),
            outcome: Outcome::Unmeasured,
        }))
    );
}

#[test]
fn an_action_with_no_gate_in_depends_on_is_refused() {
    let cfg = config("{p: {type: package, packages: [curl]}, a: {type: action, depends_on: [p]}}");
    assert_eq!(decide(&cfg, "a", &HashMap::new()), Ok(Err(Refusal::NoGate)));
}

#[test]
fn an_action_with_empty_depends_on_is_refused() {
    let cfg = config("{a: {type: action}}");
    assert_eq!(decide(&cfg, "a", &HashMap::new()), Ok(Err(Refusal::NoGate)));
}

#[test]
fn an_unknown_action_id_is_a_typed_validation_error() {
    let err = decide(&config(TWO_GATES), "nope", &HashMap::new()).unwrap_err();
    assert_eq!(err.class(), ErrorClass::Validation);
    assert!(err.to_string().contains("'nope'"), "{err}");
}

#[test]
fn a_gate_id_is_not_an_action() {
    let err = decide(&config(TWO_GATES), "g1", &HashMap::new()).unwrap_err();
    assert_eq!(err.class(), ErrorClass::Validation);
    assert!(err.to_string().contains("'g1'"), "{err}");
}
