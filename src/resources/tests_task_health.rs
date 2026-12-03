//! #1450 / #1570 regression tests: health_check timeout parsing.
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

// ── #1450: health_check timeout accepts s, m and h suffixes ──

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
    // 7s, not the 5s default: a default value cannot catch a broken `s` branch.
    let script = service_health_timeout_script("7s");
    assert!(
        script.contains("timeout 7 bash -c"),
        "7s must stay 7 seconds"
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

// ── #1570: fractional values work; unparseable values are a visible error ──

#[test]
fn health_check_timeout_fractional_seconds_round_up() {
    let script = service_health_timeout_script("1.5s");
    assert!(
        script.contains("timeout 2 bash -c"),
        "1.5s must round up to 2 seconds, not fall back to 5"
    );
}

#[test]
fn health_check_timeout_fractional_whole_value_keeps_value() {
    let script = service_health_timeout_script("30.0s");
    assert!(
        script.contains("timeout 30 bash -c"),
        "30.0s must wait 30 seconds"
    );
}

#[test]
fn health_check_timeout_fractional_minutes_round_up() {
    let script = service_health_timeout_script("1.5m");
    assert!(
        script.contains("timeout 90 bash -c"),
        "1.5m must wait 90 seconds"
    );
}

#[test]
fn health_check_timeout_unparseable_is_visible_error() {
    for bad in [
        "5x",
        "10",
        "abc",
        "0s",
        "-5s",
        ".5s",
        "5.s",
        "99999999999999999999h",
    ] {
        let script = service_health_timeout_script(bad);
        assert!(
            script.contains("invalid health_check.timeout"),
            "{bad:?} must emit a visible error, got:\n{script}"
        );
        assert!(script.contains("exit 1"), "{bad:?} must fail the task");
        assert!(
            !script.contains("timeout 5 bash -c"),
            "{bad:?} must never silently become the 5 second default"
        );
    }
}

#[test]
fn parse_health_timeout_values() {
    assert_eq!(parse_health_timeout("5s"), Ok(5));
    assert_eq!(parse_health_timeout("2m"), Ok(120));
    assert_eq!(parse_health_timeout("1h"), Ok(3600));
    assert_eq!(parse_health_timeout("1.5s"), Ok(2));
    assert_eq!(parse_health_timeout("0.1s"), Ok(1));
    assert_eq!(parse_health_timeout("0.5h"), Ok(1800));
    assert_eq!(parse_health_timeout("30.0s"), Ok(30));
    assert!(parse_health_timeout("0.0s").is_err());
    assert!(parse_health_timeout("1.2.3s").is_err());
    assert!(parse_health_timeout("18446744073709551616s").is_err());
    assert!(parse_health_timeout("18446744073709551615h").is_err());
    assert_eq!(parse_health_timeout("18446744073709551615s"), Ok(u64::MAX));
}

#[test]
fn parse_health_timeout_errors_are_typed_validation() {
    for bad in ["", "5x", "abc", "0s", "18446744073709551616s"] {
        let err = parse_health_timeout(bad).unwrap_err();
        assert_eq!(
            err.class(),
            crate::core::error::ErrorClass::Validation,
            "{bad:?}"
        );
        assert!(!err.message().is_empty(), "{bad:?}");
    }
    let err = parse_health_timeout("5x").unwrap_err();
    assert!(err.to_string().contains("'5x' has no valid unit"));
}
