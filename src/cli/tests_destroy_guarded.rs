//! Tests: FJ-CODEBUILD-001 section 4.3, the destroy direction (row 2a).
//!
//! A guarded type reaches destroy through `destroy_single_resource`, which sets
//! `state` to absent and calls `codegen::apply_script`. The refusal must stop
//! the destroy before any transport runs, must not report the resource as
//! destroyed, and must not write a destroy-log entry.
//!
//! This is a child module of `destroy`, so it can reach the private functions.
//! The parser refuses `iam_role` until its row, so the fixtures build the
//! `Resource` directly and take the machine from a config that holds no
//! resources.

use super::*;
use std::collections::HashMap;

fn iam_role() -> types::Resource {
    types::Resource {
        resource_type: types::ResourceType::IamRole,
        ..Default::default()
    }
}

fn config_with_machine_m() -> types::ForjarConfig {
    crate::core::parser::parse_config(
        "version: '1.0'\nname: test\nmachines:\n  m:\n    hostname: m\n    addr: 127.0.0.1\nresources: {}\n",
    )
    .expect("a config with one machine and no resources parses")
}

/// The reason the destroy path's own `apply_script` call gives for an iam_role
/// declared absent (destroy.rs L18-20 sets `state` to absent, then calls it).
#[test]
fn destroy_path_apply_script_refuses_iam_role_declared_absent() {
    let mut destroy_resource = iam_role();
    destroy_resource.state = Some("absent".to_string());
    let err = codegen::apply_script(&destroy_resource)
        .expect_err("destroy of a guarded type must not produce a script");
    assert_eq!(
        err,
        crate::core::codegen::dispatch_guarded::GUARDED_APPLY_REFUSAL
    );
}

#[test]
fn destroy_single_resource_refuses_iam_role_and_reports_no_success() {
    let config = config_with_machine_m();
    let machine = config.machines.get("m").expect("machine m");
    assert!(
        !destroy_single_resource("role", &iam_role(), machine),
        "a refused iam_role destroy must return false, never true"
    );
}

#[test]
fn destroy_on_machine_refuses_iam_role_and_writes_no_destroy_log_entry() {
    let config = config_with_machine_m();
    let dir = tempfile::tempdir().expect("tempdir");
    let log_path = dir.path().join("destroy-log.jsonl");
    let locks: HashMap<String, types::StateLock> = HashMap::new();
    assert!(
        !destroy_on_machine(&config, "role", &iam_role(), "m", &locks, &log_path),
        "a refused iam_role destroy must count as a failure"
    );
    assert!(
        !log_path.exists(),
        "a refused destroy must not log a pre-state entry as if it had destroyed the resource"
    );
}
