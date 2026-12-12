//! Tests for `gate comply` rule C3 (forjar#1901): one predicate and an unmeasured case.

use std::collections::BTreeMap;

use super::gate_comply_c3::{check_c3, check_c3_measure};
use super::gate_proof::Case;

type Allowlist = BTreeMap<&'static str, BTreeMap<&'static str, Vec<&'static str>>>;

fn pv_allowlist() -> Allowlist {
    BTreeMap::from([("pv", BTreeMap::from([("check", vec!["--strict"])]))])
}

fn measure_err(binary: &str, subcommand: &str, flags: &[&str], raw_shell: bool) -> String {
    let err = check_c3_measure(binary, subcommand, flags, &pv_allowlist(), raw_shell)
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("C3:"), "{err}");
    err
}

fn err_of(predicates: usize, cases: &[Case]) -> String {
    let err = check_c3(predicates, cases).unwrap_err().to_string();
    assert!(err.starts_with("C3:"), "{err}");
    err
}

#[test]
fn one_predicate_with_an_unmeasured_case_passes() {
    assert_eq!(check_c3(1, &[Case::Pass, Case::Unmeasured]), Ok(()));
}

#[test]
fn zero_predicates_is_rejected_with_the_count() {
    assert!(err_of(0, &[Case::Unmeasured]).contains("found 0"));
}

#[test]
fn two_predicates_is_rejected_with_the_count() {
    assert!(err_of(2, &[Case::Unmeasured]).contains("found 2"));
}

#[test]
fn no_unmeasured_case_is_rejected() {
    assert!(err_of(1, &[Case::Pass, Case::Fail, Case::Falsifier]).contains("unmeasured"));
}

#[test]
fn empty_cases_is_rejected_as_unmeasured() {
    assert!(err_of(1, &[]).contains("unmeasured"));
}

#[test]
fn the_predicate_error_comes_before_the_unmeasured_error() {
    let err = err_of(0, &[]);
    assert!(
        err.contains("found 0") && !err.contains("unmeasured"),
        "{err}"
    );
}

#[test]
fn allowlisted_binary_with_permitted_subcommand_and_flags_passes() {
    assert_eq!(
        check_c3_measure("pv", "check", &["--strict"], &pv_allowlist(), false),
        Ok(())
    );
}

#[test]
fn raw_shell_step_is_rejected_by_name() {
    assert!(measure_err("pv", "check", &[], true).contains("raw shell"));
}

#[test]
fn binary_absent_from_the_allowlist_is_rejected_by_name() {
    assert!(measure_err("curl", "check", &[], false).contains("curl"));
}

#[test]
fn subcommand_not_permitted_for_the_binary_is_rejected_by_name() {
    assert!(measure_err("pv", "run", &[], false).contains("`run`"));
}

#[test]
fn flag_not_permitted_for_the_subcommand_is_rejected_by_name() {
    assert!(measure_err("pv", "check", &["--strict", "--force"], false).contains("--force"));
}
