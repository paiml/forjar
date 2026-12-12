//! Tests for `gate comply`, slice 1 (forjar#1901): rule C1 and the exit code.

use super::gate_comply::{check_c1, check_c5, exit_code};
use crate::core::types::{ForjarConfig, Resource};

fn res(yaml: &str) -> Resource {
    serde_yaml_ng::from_str(yaml).unwrap()
}

/// Build a config whose `resources` is the given YAML flow mapping.
fn config(resources: &str) -> ForjarConfig {
    let yaml = format!("version: '1.0'\nname: test\nresources: {resources}");
    serde_yaml_ng::from_str(&yaml).unwrap()
}

#[test]
fn an_action_with_no_gate_fails_c5_and_names_it() {
    let err = check_c5(&config("{a: {type: action}}"))
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("C5"), "{err}");
    assert!(err.contains("'a'"), "{err}");
}

#[test]
fn an_action_guarded_by_a_gate_passes_c5() {
    let cfg = config(
        "{g: {type: gate, contract: c.yaml, script: s.sh}, a: {type: action, depends_on: [g]}}",
    );
    assert_eq!(check_c5(&cfg), Ok(()));
}

#[test]
fn an_action_whose_depends_on_names_only_a_non_gate_fails_c5() {
    let cfg = config("{p: {type: package, packages: [curl]}, a: {type: action, depends_on: [p]}}");
    let err = check_c5(&cfg).unwrap_err().to_string();
    assert!(err.starts_with("C5") && err.contains("'a'"), "{err}");
}

#[test]
fn c5_ignores_non_action_resources() {
    let cfg = config(
        "{p: {type: package, packages: [curl]}, g: {type: gate, contract: c.yaml, script: s.sh}}",
    );
    assert_eq!(check_c5(&cfg), Ok(()));
}

#[test]
fn a_gate_with_one_contract_path_passes_c1() {
    assert_eq!(
        check_c1(&res("type: gate\ncontract: c.yaml\nscript: s.sh")),
        Ok(())
    );
}

#[test]
fn c1_names_each_way_a_gate_can_break_the_one_contract_rule() {
    let cases = [
        (
            "type: gate\nscript: s.sh",
            "no contract; name exactly one contract file",
        ),
        (
            "type: gate\ncontract: [a, b]\nscript: s.sh",
            "contract is a list; name exactly one",
        ),
        (
            "type: gate\ncontract: 7\nscript: s.sh",
            "contract must be one path string",
        ),
        ("type: package\npackages: [curl]", "not a gate resource"),
    ];
    for (yaml, reason) in cases {
        assert_eq!(check_c1(&res(yaml)), Err(reason), "{yaml}");
    }
}

#[test]
fn exit_code_is_zero_only_when_every_result_passes() {
    assert_eq!(exit_code(&[Ok(()), Ok(())]), 0);
    assert_eq!(exit_code(&[Ok(()), Err("x")]), 1);
    assert_eq!(exit_code(&[Err("x")]), 1);
}

#[test]
fn an_empty_run_is_exit_2_not_a_pass() {
    assert_eq!(exit_code(&[]), 2);
}
