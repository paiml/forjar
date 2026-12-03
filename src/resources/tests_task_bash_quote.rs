//! #1449 regression tests: a single quote in a task command must stay inside
//! the `bash -c '...'` argument for service, health-check and gate commands.

use super::task::*;
use crate::core::types::{
    HealthCheck, MachineTarget, QualityGate, Resource, ResourceType, TaskMode,
};

fn task(cmd: &str) -> Resource {
    Resource {
        resource_type: ResourceType::Task,
        machine: MachineTarget::Single("worker".to_string()),
        command: Some(cmd.to_string()),
        ..Default::default()
    }
}

#[test]
fn service_command_with_single_quote_is_escaped_inside_bash_c() {
    let mut r = task("echo 'hi'");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("api".into());
    let script = apply_script(&r);
    assert!(
        script.contains(r#"nohup bash -c 'echo '"'"'hi'"'"''"#),
        "quote must be escaped in the service command, got:\n{script}"
    );
}

#[test]
fn service_health_check_with_single_quote_is_escaped_inside_bash_c() {
    let mut r = task("python server.py");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("api".into());
    r.health_check = Some(HealthCheck {
        command: "echo 'ok'".into(),
        timeout: Some("5s".into()),
        retries: Some(1),
        ..Default::default()
    });
    let script = apply_script(&r);
    assert!(
        script.contains(r#"timeout 5 bash -c 'echo '"'"'ok'"'"''"#),
        "quote must be escaped in the health check, got:\n{script}"
    );
}

#[test]
fn dispatch_gate_with_single_quote_is_escaped_inside_bash_c() {
    let mut r = task("true");
    r.task_mode = Some(TaskMode::Dispatch);
    r.quality_gate = Some(QualityGate {
        command: Some("test -f 'gate.txt'".into()),
        ..Default::default()
    });
    let script = apply_script(&r);
    assert!(
        script.contains(r#"if ! bash -c 'test -f '"'"'gate.txt'"'"''; then"#),
        "quote must be escaped in the dispatch gate, got:\n{script}"
    );
}

#[test]
fn bash_c_command_keeps_its_newlines() {
    let mut r = task("echo a\necho 'b'");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("api".into());
    let script = apply_script(&r);
    assert!(
        script.contains("nohup bash -c 'echo a\necho '\"'\"'b'\"'\"''"),
        "a multi-line command must keep its line breaks, got:\n{script}"
    );
}
