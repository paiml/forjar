//! #1448 regression tests: the drift state query hashes each output artifact
//! where the task wrote it, which is under `working_dir` when one is set.

use super::task::*;
use crate::core::types::{MachineTarget, Resource, ResourceType};

fn task_with_artifacts(working_dir: Option<&str>, artifacts: &[&str]) -> Resource {
    Resource {
        resource_type: ResourceType::Task,
        machine: MachineTarget::Single("worker".to_string()),
        command: Some("train".to_string()),
        working_dir: working_dir.map(str::to_string),
        output_artifacts: artifacts.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
}

#[test]
fn state_query_artifacts_resolve_under_working_dir() {
    let r = task_with_artifacts(Some("/srv/w"), &["model.bin"]);
    let script = state_query_script(&r);
    assert!(
        script.contains("b3sum '/srv/w/model.bin'"),
        "artifact must be hashed under working_dir, got:\n{script}"
    );
    assert!(
        !script.contains("b3sum 'model.bin'"),
        "bare name hashes the wrong file, got:\n{script}"
    );
    assert!(
        script.contains("missing:model.bin"),
        "the missing marker keeps the declared name, got:\n{script}"
    );
}

#[test]
fn state_query_artifacts_without_working_dir_stay_bare() {
    let r = task_with_artifacts(None, &["model.bin"]);
    let script = state_query_script(&r);
    assert!(
        script.contains("b3sum 'model.bin'"),
        "no working_dir keeps the bare name, got:\n{script}"
    );
}

#[test]
fn state_query_absolute_artifact_ignores_working_dir() {
    let r = task_with_artifacts(Some("/srv/w"), &["/opt/x.bin"]);
    let script = state_query_script(&r);
    assert!(
        script.contains("b3sum '/opt/x.bin'"),
        "an absolute artifact is already a full path, got:\n{script}"
    );
}
