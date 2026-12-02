//! #1450 regression tests: health_check timeout accepts s, m and h suffixes.
//! Split out of tests_task.rs, which is over the 500-line file-health limit.

use super::task::*;
use crate::core::types::{MachineTarget, Resource, ResourceType, TaskMode};

fn make_task_resource(cmd: &str) -> Resource {
    Resource {
        resource_type: ResourceType::Task,
        machine: MachineTarget::Single("worker".to_string()),
        command: Some(cmd.to_string()),
        ..Default::default()
    }
}

// ── #1450: health_check timeout accepts s, m and h suffixes ──

fn service_health_timeout_script(timeout: &str) -> String {
    let mut r = make_task_resource("python server.py");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("api".into());
    r.health_check = Some(crate::core::types::HealthCheck {
        command: "curl -sf http://localhost:8080/health".into(),
        timeout: Some(timeout.into()),
        retries: Some(1),
        ..Default::default()
    });
    apply_script(&r)
}

#[test]
fn health_check_timeout_minutes() {
    let script = service_health_timeout_script("2m");
    assert!(
        script.contains("timeout 120 bash -c"),
        "2m must wait 120 seconds, got script without `timeout 120 bash -c`"
    );
    assert!(
        !script.contains("timeout 5 bash -c"),
        "2m must not silently fall back to 5 seconds"
    );
}

#[test]
fn health_check_timeout_seconds_unchanged() {
    let script = service_health_timeout_script("5s");
    assert!(
        script.contains("timeout 5 bash -c"),
        "5s must stay 5 seconds"
    );
}

#[test]
fn health_check_timeout_hours() {
    let script = service_health_timeout_script("1h");
    assert!(
        script.contains("timeout 3600 bash -c"),
        "1h must be 3600 seconds"
    );
}
