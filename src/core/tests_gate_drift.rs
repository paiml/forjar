//! Tests for the gate script drift check (forjar#2000): exact byte equality.

use super::gate_drift::{drift_verdict, is_drift};
use super::gate_run::Outcome;

#[test]
fn equal_bytes_is_not_drift() {
    assert!(!is_drift(b"set -e\necho ok\n", b"set -e\necho ok\n"));
}

#[test]
fn one_differing_byte_is_drift() {
    assert!(is_drift(b"set -e\necho ok\n", b"set -e\necho oK\n"));
}

#[test]
fn prefix_is_drift() {
    assert!(is_drift(b"set -e\n", b"set -e\necho ok\n"));
    assert!(is_drift(b"set -e\necho ok\n", b"set -e\n"));
}

#[test]
fn both_empty_is_not_drift() {
    assert!(!is_drift(b"", b""));
}

#[test]
fn one_empty_one_not_is_drift() {
    assert!(is_drift(b"", b"echo ok\n"));
    assert!(is_drift(b"echo ok\n", b""));
}

#[test]
fn trailing_newline_difference_is_drift() {
    assert!(is_drift(b"echo ok\n", b"echo ok"));
}

#[test]
fn crlf_vs_lf_is_drift() {
    assert!(is_drift(b"echo ok\r\n", b"echo ok\n"));
}

#[test]
fn matching_script_maps_to_no_verdict() {
    assert_eq!(drift_verdict("g", b"echo ok\n", b"echo ok\n"), None);
}

#[test]
fn one_changed_byte_maps_to_unmeasured_with_drift_reason() {
    let v = drift_verdict("g", b"set -e\necho ok\n", b"set -e\necho oK\n").unwrap();
    assert_eq!(v.outcome, Outcome::Unmeasured);
    assert_eq!(v.line, "GATE g UNMEASURED reason=script-drift step=-");
}

#[test]
fn empty_committed_script_maps_to_unmeasured_with_drift_reason() {
    let v = drift_verdict("g", b"echo ok\n", b"").unwrap();
    assert_eq!(v.outcome, Outcome::Unmeasured);
    assert!(v.line.contains("drift"), "{}", v.line);
}
