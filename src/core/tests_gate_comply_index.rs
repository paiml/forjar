//! Tests for the per-commit comply index check (forjar#2050).

use super::gate_comply_index::{check_comply_index, index_exit_code};

fn gates(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

#[test]
fn gate_comply_index_absent_is_exit_2() {
    let r = check_comply_index(None, "abc", "g1", &gates(&["g1"]));
    let msg = r.as_ref().unwrap_err().to_string();
    assert!(msg.contains("index absent"), "{msg}");
    assert_eq!(index_exit_code(&r), 2);
}

#[test]
fn gate_comply_index_current_is_exit_0() {
    let r = check_comply_index(Some("abc"), "abc", "g1", &gates(&["g1"]));
    assert!(r.is_ok());
    assert_eq!(index_exit_code(&r), 0);
}

#[test]
fn gate_comply_index_stale_names_both_commits_exit_2() {
    let r = check_comply_index(Some("abc"), "def", "g1", &gates(&["g1"]));
    let msg = r.as_ref().unwrap_err().to_string();
    assert!(msg.contains("index is stale"), "{msg}");
    assert!(msg.contains("abc") && msg.contains("def"), "{msg}");
    assert_eq!(index_exit_code(&r), 2);
}

#[test]
fn gate_comply_index_empty_head_is_exit_2() {
    let r = check_comply_index(Some("abc"), "", "g1", &gates(&["g1"]));
    assert!(r.is_err());
    assert_eq!(index_exit_code(&r), 2);
}

#[test]
fn gate_comply_index_gate_absent_from_current_index_is_exit_2() {
    let r = check_comply_index(Some("abc"), "abc", "g9", &gates(&["g1", "g2"]));
    let msg = r.as_ref().unwrap_err().to_string();
    assert!(msg.contains("g9"), "{msg}");
    assert_eq!(index_exit_code(&r), 2);
}

#[test]
fn gate_comply_index_empty_index_is_treated_as_absent() {
    let r = check_comply_index(Some(""), "abc", "g1", &gates(&["g1"]));
    let msg = r.as_ref().unwrap_err().to_string();
    assert!(msg.contains("index absent"), "{msg}");
    assert_eq!(index_exit_code(&r), 2);
}
