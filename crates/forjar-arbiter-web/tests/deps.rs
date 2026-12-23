//! The page crate is its own workspace, so the engine crate's dependency test does not see it.

use serde_json::Value;
use std::process::Command;

const ALLOWED: &[&str] = &["forjar-arbiter", "forjar-contracts-macros", "serde_json"];

#[test]
fn the_page_uses_only_the_agreed_crates() {
    let out = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--locked", "--format-version", "1"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: Value = serde_json::from_slice(&out.stdout).expect("metadata is JSON");
    let packages = meta["packages"].as_array().expect("packages");
    assert_eq!(packages.len(), 1, "one crate in this workspace");
    let deps = packages[0]["dependencies"]
        .as_array()
        .expect("dependencies");
    let mut names: Vec<&str> = deps.iter().filter_map(|d| d["name"].as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names, ALLOWED);
}
