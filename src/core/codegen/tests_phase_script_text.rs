//! Tests: FJ-CODEBUILD-001 section 4.3, the split of `emit_for_cli` into a
//! function that returns the script text for a resolved resource and a phase.
//! The text function takes no config file, so these run without parsing.

use super::dispatch_guarded::GUARDED_APPLY_REFUSAL;
use super::{apply_script, check_script, phase_script_text, reaper_phase, state_query_script};
use crate::core::types::{Resource, ResourceType};

fn file_resource() -> Resource {
    Resource {
        resource_type: ResourceType::File,
        path: Some("/etc/forjar-test-2180".to_string()),
        content: Some("hello".to_string()),
        ..Default::default()
    }
}

#[test]
fn phase_script_text_apply_is_the_apply_script() {
    let r = file_resource();
    let text = phase_script_text(&r, "apply").expect("apply text");
    assert_eq!(text, apply_script(&r).expect("apply_script"));
}

#[test]
fn phase_script_text_check_is_the_check_script() {
    let r = file_resource();
    let text = phase_script_text(&r, "check").expect("check text");
    assert_eq!(text, check_script(&r).expect("check_script"));
}

#[test]
fn phase_script_text_state_query_is_the_state_query_script() {
    let r = file_resource();
    let text = phase_script_text(&r, "state-query").expect("state-query text");
    assert_eq!(text, state_query_script(&r).expect("state_query_script"));
}

#[test]
fn phase_script_text_reaper_refusal_is_the_reaper_phase_refusal() {
    // `reaper` is defined only for disk_budget, so a file resource is refused
    // by `reaper_phase` itself; the text function must pass that refusal on.
    let r = file_resource();
    let expected = reaper_phase(&r).expect_err("reaper_phase refuses a file");
    let err = phase_script_text(&r, "reaper").expect_err("reaper text must refuse a file");
    assert_eq!(err.into_message(), expected);
}

#[test]
fn phase_script_text_refuses_an_unknown_phase_with_its_text() {
    let err =
        phase_script_text(&file_resource(), "nope").expect_err("an unknown phase must be refused");
    assert_eq!(err.into_message(), "unknown phase: nope");
}

#[test]
fn phase_script_text_gives_no_text_for_a_guarded_type() {
    let r = Resource {
        resource_type: ResourceType::IamRole,
        ..Default::default()
    };
    let err =
        phase_script_text(&r, "apply").expect_err("a guarded type must not produce apply text");
    assert_eq!(err.into_message(), GUARDED_APPLY_REFUSAL);
}

#[test]
fn emit_for_cli_refuses_a_sensitive_file_before_printing_its_script() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("forjar.yaml");
    let cfg = r#"version: "1.0"
name: sensitive-2190
machines:
  m:
    hostname: m
    addr: 127.0.0.1
resources:
  s:
    type: file
    machine: m
    path: /etc/forjar-test-2190
    content: hunter2
    sensitive: true
"#;
    std::fs::write(&file, cfg).expect("write");
    let err = super::emit_for_cli(&file, "s", "apply")
        .expect_err("a sensitive file must be refused before its script is printed");
    assert!(err.contains("codegen does not print its script"), "{err}");
    assert!(!err.contains("hunter2"), "{err}");
}
