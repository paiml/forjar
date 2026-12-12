//! Tests for `gate comply`, slice 1 (forjar#1901): rule C1 and the exit code.

use super::gate_comply::{
    check_c1, check_c1_all, check_c2, check_c5, exit_code, report, report_exit_code, Outcome, Row,
};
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

#[test]
fn c2_passes_when_the_committed_script_equals_a_fresh_generation() {
    assert_eq!(check_c2(Some("a\nb\n"), "a\nb\n"), Ok(()));
}

#[test]
fn c2_names_the_first_differing_line() {
    assert_eq!(
        check_c2(Some("a\nb\nc\n"), "a\nX\nc\n")
            .unwrap_err()
            .to_string(),
        "C2: committed script differs from a fresh generation at line 2"
    );
}

#[test]
fn c2_catches_a_length_only_difference_in_either_direction() {
    let extra_in_fresh = check_c2(Some("a\nb\n"), "a\nb\nc\n")
        .unwrap_err()
        .to_string();
    let extra_in_committed = check_c2(Some("a\nb\nc\n"), "a\nb\n")
        .unwrap_err()
        .to_string();
    assert_eq!(
        extra_in_fresh,
        "C2: committed script differs from a fresh generation at line 3"
    );
    assert_eq!(extra_in_committed, extra_in_fresh);
}

#[test]
fn c2_treats_a_missing_final_newline_as_a_difference() {
    assert_eq!(
        check_c2(Some("a\n"), "a").unwrap_err().to_string(),
        "C2: committed script differs from a fresh generation at line 1"
    );
}

#[test]
fn c2_fails_when_the_committed_script_is_absent() {
    assert_eq!(
        check_c2(None, "a\n").unwrap_err().to_string(),
        "C2: committed script is absent"
    );
}

#[test]
fn check_c1_all_maps_c1_over_each_gate_in_file_order_and_skips_the_rest() {
    let cfg = config(
        "{g1: {type: gate, contract: c.yaml, script: s.sh}, p: {type: package, packages: [curl]}, g2: {type: gate, script: s.sh}}",
    );
    assert_eq!(
        check_c1_all(&cfg),
        vec![
            ("g1".to_string(), Ok(())),
            (
                "g2".to_string(),
                Err("no contract; name exactly one contract file")
            ),
        ]
    );
}

#[test]
fn check_c1_all_reports_a_contract_list_as_that_gates_error() {
    let cfg = config("{g: {type: gate, contract: [a.yaml, b.yaml], script: s.sh}}");
    assert_eq!(
        check_c1_all(&cfg),
        vec![("g".to_string(), Err("contract is a list; name exactly one"))]
    );
}

#[test]
fn check_c1_all_on_a_config_with_no_gate_is_empty_and_exits_2() {
    let cfg = config("{p: {type: package, packages: [curl]}}");
    let results = check_c1_all(&cfg);
    assert!(results.is_empty());
    let rs: Vec<_> = results.iter().map(|(_, r)| *r).collect();
    assert_eq!(exit_code(&rs), 2);
}

#[test]
fn check_c1_all_with_one_passing_gate_exits_0() {
    let cfg = config("{g: {type: gate, contract: c.yaml, script: s.sh}}");
    let rs: Vec<_> = check_c1_all(&cfg).into_iter().map(|(_, r)| r).collect();
    assert_eq!(exit_code(&rs), 0);
}

#[test]
fn report_adds_a_c2_row_beside_each_gates_c1_row_and_c2_is_never_a_pass() {
    let cfg = config(
        "{g1: {type: gate, contract: c.yaml, script: s.sh}, g2: {type: gate, script: s.sh}}",
    );
    let rows = report(&cfg, None).unwrap();
    let shape: Vec<(&str, &str)> = rows.iter().map(|r| (r.gate.as_str(), r.rule)).collect();
    assert_eq!(
        shape,
        vec![("g1", "C1"), ("g1", "C2"), ("g2", "C1"), ("g2", "C2")]
    );
    for r in rows.iter().filter(|r| r.rule == "C2") {
        assert!(
            matches!(&r.outcome, Outcome::NotMeasured(why) if why.contains("no fresh-generation source")),
            "{r:?}"
        );
    }
}

#[test]
fn a_gate_that_passes_c1_is_not_a_pass_overall() {
    let cfg = config("{g: {type: gate, contract: c.yaml, script: s.sh}}");
    let rows = report(&cfg, Some("g")).unwrap();
    assert_eq!(rows[0].outcome, Outcome::Pass);
    assert_eq!(report_exit_code(&rows), 2);
}

#[test]
fn a_measured_fail_beats_an_unmeasured_row_and_exits_1() {
    let row = |rule, outcome| Row {
        gate: "g".to_string(),
        rule,
        outcome,
    };
    let fail = row("C1", Outcome::Fail("no contract".to_string()));
    let unmeasured = row("C2", Outcome::NotMeasured("no generator"));
    assert_eq!(report_exit_code(&[unmeasured.clone(), fail]), 1);
    assert_eq!(report_exit_code(&[unmeasured]), 2);
}

#[test]
fn check_c1_all_with_one_passing_and_one_failing_gate_exits_1() {
    let cfg = config(
        "{g1: {type: gate, contract: c.yaml, script: s.sh}, g2: {type: gate, script: s.sh}}",
    );
    let rs: Vec<_> = check_c1_all(&cfg).into_iter().map(|(_, r)| r).collect();
    assert_eq!(exit_code(&rs), 1);
}
