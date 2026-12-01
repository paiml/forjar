//! #1448: drift hashing resolves output artifacts where the task wrote them.
use super::task::*;
use crate::core::types::{MachineTarget, Resource, ResourceType};

/// With a working_dir, the BLAKE3 query must hash the artifact under it, the
/// same path the completion check looks at.
#[test]
fn state_query_artifacts_resolve_under_working_dir() {
    let r = Resource {
        resource_type: ResourceType::Task,
        machine: MachineTarget::Single("worker".to_string()),
        command: Some("make".to_string()),
        working_dir: Some("/srv/w".to_string()),
        output_artifacts: vec!["model.bin".to_string()],
        ..Default::default()
    };
    let script = state_query_script(&r);
    assert!(
        script.contains("b3sum '/srv/w/model.bin'"),
        "query must hash the artifact under working_dir: {script}"
    );
}
