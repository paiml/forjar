//! Tests for `gate comply`, slice 1 (forjar#1901): rule C1 and the exit code.

use super::gate_comply::{check_c1, check_c2, exit_code};
use crate::core::types::Resource;

fn res(yaml: &str) -> Resource {
    serde_yaml_ng::from_str(yaml).unwrap()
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
        check_c2(Some("a\nb\nc\n"), "a\nX\nc\n"),
        Err("C2: committed script differs from a fresh generation at line 2".to_string())
    );
}

#[test]
fn c2_catches_a_length_only_difference_in_either_direction() {
    let extra_in_fresh = check_c2(Some("a\nb\n"), "a\nb\nc\n");
    let extra_in_committed = check_c2(Some("a\nb\nc\n"), "a\nb\n");
    assert_eq!(
        extra_in_fresh,
        Err("C2: committed script differs from a fresh generation at line 3".to_string())
    );
    assert_eq!(extra_in_committed, extra_in_fresh);
}

#[test]
fn c2_treats_a_missing_final_newline_as_a_difference() {
    assert_eq!(
        check_c2(Some("a\n"), "a"),
        Err("C2: committed script differs from a fresh generation at line 1".to_string())
    );
}

#[test]
fn c2_fails_when_the_committed_script_is_absent() {
    assert_eq!(
        check_c2(None, "a\n"),
        Err("C2: committed script is absent".to_string())
    );
}
