//! R297/R298a (supersedes forjar#624): `.github/workflows/nightly.yml` is
//! retired; `release.yml` remains the sole producer of Linux musl + gnu
//! release binaries.

use serde_yaml_ng::Value;
use std::path::Path;

#[test]
fn nightly_workflow_is_retired_and_release_ships_musl_targets() {
    let nightly = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/nightly.yml");
    assert!(
        !nightly.exists(),
        "R297/R298a: .github/workflows/nightly.yml must remain retired"
    );
    let rel_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/release.yml");
    let text = std::fs::read_to_string(&rel_path).expect("read release.yml");
    let wf: Value = serde_yaml_ng::from_str(&text).expect("parse release.yml");
    let targets: Vec<&str> = wf["jobs"]["build-binaries"]["strategy"]["matrix"]["include"]
        .as_sequence()
        .expect("release.yml build-binaries matrix")
        .iter()
        .filter_map(|leg| leg.get("target").and_then(Value::as_str))
        .collect();
    assert!(
        targets.contains(&"x86_64-unknown-linux-musl")
            && targets.contains(&"aarch64-unknown-linux-musl"),
        "release.yml build-binaries must ship both musl targets; got {targets:?}"
    );
}
