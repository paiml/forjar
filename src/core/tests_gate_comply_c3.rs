//! Tests for `gate comply` rule C3 (forjar#1901): one predicate and an unmeasured case.

use super::gate_comply_c3::check_c3;
use super::gate_proof::Case;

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
