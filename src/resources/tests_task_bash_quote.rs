//! #1449: a task command with a single quote reaches the inner `bash -c` unchanged.
use super::task::*;
use crate::core::types::{
    MachineTarget, PipelineStage, QualityGate, Resource, ResourceType, TaskMode,
};

fn task(cmd: &str) -> Resource {
    Resource {
        resource_type: ResourceType::Task,
        machine: MachineTarget::Single("worker".to_string()),
        command: Some(cmd.to_string()),
        ..Default::default()
    }
}

/// Service command (apply.rs nohup line): `echo 'hi'` must be quoted as one word.
#[test]
fn task_bash_c_escapes_apostrophe() {
    let mut r = task("echo 'hi'");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("api".into());
    let script = apply_script(&r);
    assert!(
        script.contains("bash -c 'echo '\"'\"'hi'\"'\"''"),
        "service command: {script}"
    );
}

/// Health check (apply.rs probe line).
#[test]
fn task_bash_c_escapes_health_check() {
    let mut r = task("python server.py");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("api".into());
    r.health_check = Some(crate::core::types::HealthCheck {
        command: "curl 'x'".into(),
        retries: Some(1),
        ..Default::default()
    });
    let script = apply_script(&r);
    assert!(
        script.contains("bash -c 'curl '\"'\"'x'\"'\"''"),
        "health check: {script}"
    );
}

/// Dispatch pre-flight gate (apply.rs gate line).
#[test]
fn task_bash_c_escapes_quality_gate() {
    let mut r = task("true");
    r.task_mode = Some(TaskMode::Dispatch);
    r.quality_gate = Some(QualityGate {
        command: Some("echo 'gate'".into()),
        ..Default::default()
    });
    let script = apply_script(&r);
    assert!(
        script.contains("bash -c 'echo '\"'\"'gate'\"'\"''"),
        "quality gate: {script}"
    );
}

/// Pipeline gate stage (check.rs gate line).
#[test]
fn task_bash_c_escapes_pipeline_gate_stage() {
    let mut r = task("true");
    r.task_mode = Some(TaskMode::Pipeline);
    r.stages = vec![PipelineStage {
        name: "g".into(),
        command: Some("echo 'g'".into()),
        gate: true,
        ..Default::default()
    }];
    let script = apply_script(&r);
    assert!(
        script.contains("bash -c 'echo '\"'\"'g'\"'\"''"),
        "pipeline gate: {script}"
    );
}
