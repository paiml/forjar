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
    // Without the HEAD guard this input reports "index is stale" instead,
    // so the message assertion is what pins the guard.
    let r = check_comply_index(Some("abc"), "", "g1", &gates(&["g1"]));
    let msg = r.as_ref().unwrap_err().to_string();
    assert!(msg.contains("HEAD commit is empty"), "{msg}");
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

#[test]
fn gate_comply_index_empty_gate_matching_empty_entry_is_exit_2() {
    let r = check_comply_index(Some("abc"), "abc", "", &gates(&[""]));
    assert!(r.is_err());
    assert_eq!(index_exit_code(&r), 2);
}

#[test]
fn gate_comply_index_whitespace_identities_are_exit_2() {
    // Blank HEAD trips the HEAD guard first, so it reports HEAD, not the index.
    let r = check_comply_index(Some("  "), "  ", "g1", &gates(&["g1"]));
    let msg = r.as_ref().unwrap_err().to_string();
    assert!(msg.contains("HEAD commit is empty"), "{msg}");
    assert_eq!(index_exit_code(&r), 2);
    // Blank index with a real HEAD reaches the index guard.
    let r = check_comply_index(Some("  "), "abc", "g1", &gates(&["g1"]));
    let msg = r.as_ref().unwrap_err().to_string();
    assert!(msg.contains("index absent"), "{msg}");
    assert_eq!(index_exit_code(&r), 2);
    let r = check_comply_index(Some("abc"), "abc", " ", &gates(&[" "]));
    assert!(r.is_err());
    assert_eq!(index_exit_code(&r), 2);
}

#[test]
fn gate_comply_index_blank_gate_id_is_exit_2() {
    // Gate list is clean, so only the blank-gate guard can name the gate
    // as blank. Without it this input falls through to "gate absent".
    let r = check_comply_index(Some("abc"), "abc", "", &gates(&["g1"]));
    let msg = r.as_ref().unwrap_err().to_string();
    assert!(msg.contains("gate id is empty or blank"), "{msg}");
    assert_eq!(index_exit_code(&r), 2);
}

#[test]
fn gate_comply_index_blank_entry_in_gate_list_is_exit_2() {
    let r = check_comply_index(Some("abc"), "abc", "g1", &gates(&["g1", ""]));
    let msg = r.as_ref().unwrap_err().to_string();
    assert!(msg.contains("blank gate id"), "{msg}");
    assert_eq!(index_exit_code(&r), 2);
}
