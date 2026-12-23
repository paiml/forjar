//! The page crate is its own workspace, so the engine crate's dependency test does not see it.

use serde_json::{json, Value};
use std::process::Command;

const ALLOWED: &[&str] = &[
    "aprender-present-lib",
    "forjar-arbiter",
    "forjar-contracts-macros",
    "js-sys",
    "serde_json",
    "web-sys",
];

/// Allowed for tests only: refused as a normal or a build dependency.
const TESTS_ONLY: &str = "aprender-test-lib";

/// The names in `deps` that are not agreed, or not agreed for the way they are used.
fn refused(deps: &[Value]) -> Vec<&str> {
    let agreed =
        |name: &str, kind: &Value| ALLOWED.contains(&name) || name == TESTS_ONLY && kind == "dev";
    deps.iter()
        .filter_map(|d| Some((d["name"].as_str()?, &d["kind"])))
        .filter(|(name, kind)| !agreed(name, kind))
        .map(|(name, _)| name)
        .collect()
}

#[test]
fn the_browser_library_is_refused_outside_tests() {
    let planted = |kind: Value| [json!({"name": TESTS_ONLY, "kind": kind})];
    assert_eq!(refused(&planted(Value::Null)), [TESTS_ONLY], "normal");
    assert_eq!(refused(&planted(json!("build"))), [TESTS_ONLY], "build");
    assert!(refused(&planted(json!("dev"))).is_empty());
}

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
    assert!(refused(deps).is_empty(), "{:?}", refused(deps));
    names.retain(|&name| name != TESTS_ONLY);
    assert_eq!(names, ALLOWED);
    for name in ["aprender-present-lib", TESTS_ONLY] {
        let dep = deps.iter().find(|d| d["name"] == name).expect("listed");
        assert_eq!(dep["req"], "=0.82.0", "{name}: one pinned version");
    }
}
