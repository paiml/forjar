//! Tests for `gate comply` rule C3 (forjar#1901): one predicate, an unmeasured case,
//! and allowlisted measure steps.

use std::collections::HashMap;

use super::gate_comply_c3::{check_c3, check_c3_step};
use super::gate_proof::Case;

fn pv_allowlist() -> HashMap<&'static str, HashMap<&'static str, Vec<&'static str>>> {
    HashMap::from([("pv", HashMap::from([("check", vec!["--strict"])]))])
}

fn step_err(raw_shell: bool, binary: &str, subcommand: &str, flags: &[&str]) -> String {
    let allowlist = pv_allowlist();
    let err = check_c3_step(raw_shell, binary, subcommand, flags, &allowlist)
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("C3:"), "{err}");
    err
}

#[test]
fn allowlisted_binary_subcommand_and_flag_passes() {
    let allowlist = pv_allowlist();
    assert_eq!(
        check_c3_step(false, "pv", "check", &["--strict"], &allowlist),
        Ok(())
    );
}

#[test]
fn raw_shell_step_is_rejected() {
    assert!(step_err(true, "", "", &[]).contains("raw shell"));
}

#[test]
fn binary_absent_from_the_allowlist_is_rejected() {
    assert!(step_err(false, "curl", "get", &[]).contains("curl"));
}

#[test]
fn subcommand_not_permitted_for_the_binary_is_rejected() {
    assert!(step_err(false, "pv", "run", &[]).contains("'run'"));
}

#[test]
fn flag_not_permitted_for_the_subcommand_is_rejected() {
    assert!(step_err(false, "pv", "check", &["--force"]).contains("'--force'"));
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
