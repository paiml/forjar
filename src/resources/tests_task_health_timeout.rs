//! #1450: `health_check.timeout` accepts s, m and h suffixes.
use super::task::*;
use crate::core::types::{MachineTarget, Resource, ResourceType, TaskMode};

/// `2m` must wait 120 seconds; `5s` stays 5 and `1h` is 3600.
#[test]
fn health_check_timeout_minutes() {
    let mk = |t: &str| {
        let r = Resource {
            resource_type: ResourceType::Task,
            machine: MachineTarget::Single("worker".to_string()),
            command: Some("python server.py".to_string()),
            task_mode: Some(TaskMode::Service),
            name: Some("api".into()),
            health_check: Some(crate::core::types::HealthCheck {
                command: "curl -sf http://localhost:8080/health".into(),
                timeout: Some(t.into()),
                retries: Some(1),
                ..Default::default()
            }),
            ..Default::default()
        };
        apply_script(&r)
    };
    assert!(
        mk("2m").contains("timeout 120 bash -c"),
        "2m must wait 120s"
    );
    assert!(mk("5s").contains("timeout 5 bash -c"), "5s must stay 5s");
    assert!(
        mk("1h").contains("timeout 3600 bash -c"),
        "1h must wait 3600s"
    );
}
