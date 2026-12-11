//! `action` kind, slice 1: validate rules (#1923).

use super::*;

const GATE: &str = "  g:\n    type: gate\n    contract: c.yaml\n    script: s.sh\n";

/// Messages `validate_config` reports for `resources` under a fixed header.
fn errors_for(resources: &str) -> Vec<String> {
    let yaml = format!("version: \"1.0\"\nname: t\nresources:\n{resources}");
    let config = parse_config(&yaml).unwrap();
    validate_config(&config)
        .into_iter()
        .map(|e| e.message)
        .collect()
}

#[test]
fn action_without_depends_on_is_refused() {
    let msgs = errors_for(&format!("{GATE}  a:\n    type: action\n"));
    assert_eq!(
        msgs,
        ["resource 'a' (action): no depends_on; name at least one gate"]
    );
}

#[test]
fn action_depending_on_a_non_gate_only_is_refused() {
    let pkg = "  p:\n    type: package\n    provider: apt\n    packages: [curl]\n";
    let msgs = errors_for(&format!(
        "{pkg}  a:\n    type: action\n    depends_on: [p]\n"
    ));
    assert_eq!(msgs, ["resource 'a' (action): depends_on names no gate"]);
}

#[test]
fn action_guarded_by_a_gate_validates_clean() {
    let msgs = errors_for(&format!(
        "{GATE}  a:\n    type: action\n    depends_on: [g]\n"
    ));
    assert!(msgs.is_empty(), "unexpected: {msgs:?}");
}

#[test]
fn plan_apply_and_drift_refuse_an_action() {
    // Action alone: refuse_unrun_gates reports the first gate or action it
    // finds, so a gate in the same config would be named instead.
    let yaml = "version: \"1.0\"\nname: t\nresources:\n  a:\n    type: action\n";
    let config = parse_config(yaml).unwrap();
    let err = refuse_unrun_gates(&config).unwrap_err().to_string();
    assert!(err.contains("resource 'a' (action)"), "{err}");
}

#[test]
fn action_with_a_gate_among_other_dependencies_validates_clean() {
    let pkg = "  p:\n    type: package\n    provider: apt\n    packages: [curl]\n";
    let deps = format!("{pkg}{GATE}  a:\n    type: action\n    depends_on: [p, g]\n");
    assert!(errors_for(&deps).is_empty());
}
