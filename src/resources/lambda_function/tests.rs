//! W08a: until handlers land, every script fails loudly.

use crate::core::codegen;
use crate::core::types::{Resource, ResourceType};

#[test]
fn every_script_refuses_with_exit_one() {
    let r = Resource {
        resource_type: ResourceType::LambdaFunction,
        ..Default::default()
    };
    for script in [
        codegen::check_script(&r),
        codegen::apply_script(&r),
        codegen::state_query_script(&r),
    ] {
        let script = script.expect("routed");
        let out = std::process::Command::new("bash")
            .args(["-c", &script])
            .output()
            .expect("bash runs");
        assert_eq!(out.status.code(), Some(1), "{script}");
        assert!(out.stdout.is_empty(), "{script}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("not implemented"), "{err}");
    }
}
