//! Dependency allowlist: every direct dependency of every `forjar-arbiter*` crate must be
//! on the list. Names come from `cargo metadata`, so every table, target, rename and
//! workspace-inherited dependency is read with its real package name.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const ALLOWED: &[&str] = &[
    "aprender-contracts-macros",
    "serde",
    "serde_json",
    "serde_yaml_ng",
];

/// `cargo metadata` for the workspace at `dir`, run by the cargo that runs this test.
fn metadata(dir: &Path) -> Value {
    let cargo = std::env::var("CARGO").expect("cargo sets CARGO");
    let out = Command::new(cargo)
        .args([
            "metadata",
            "--no-deps",
            "--offline",
            "--format-version",
            "1",
        ])
        .current_dir(dir)
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("metadata is JSON")
}

/// Every package's manifest path with each unlisted direct dependency's real name.
fn unlisted(meta: &Value) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for pkg in meta["packages"].as_array().expect("packages") {
        let path = PathBuf::from(pkg["manifest_path"].as_str().expect("manifest_path"));
        for dep in pkg["dependencies"].as_array().expect("dependencies") {
            let name = dep["name"].as_str().expect("name");
            if !ALLOWED.contains(&name) {
                out.push((path.clone(), name.to_string()));
            }
        }
    }
    out
}

/// True for a manifest in a folder named `forjar-arbiter*`.
fn is_arbiter(manifest: &Path) -> bool {
    manifest
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n.to_string_lossy().starts_with("forjar-arbiter"))
}

#[test]
fn dependency_allowlist_holds() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let meta = metadata(dir);
    let listed: Vec<PathBuf> = all_manifests(&meta);
    let mut checked = 0;
    for entry in fs::read_dir(dir.join("..")).expect("crates dir") {
        let folder = entry.expect("entry").path();
        let manifest = folder.join("Cargo.toml");
        if !is_arbiter(&manifest) || !manifest.is_file() {
            continue;
        }
        checked += 1;
        let want = fs::canonicalize(&manifest).expect("canonical");
        let found = listed
            .iter()
            .any(|p| fs::canonicalize(p).is_ok_and(|c| c == want));
        assert!(found, "{} is not in cargo metadata", manifest.display());
    }
    assert!(checked >= 1, "no forjar-arbiter manifest was read");
    let bad: Vec<String> = unlisted(&meta)
        .into_iter()
        .filter(|(p, _)| is_arbiter(p))
        .map(|(p, n)| format!("{}: {n}", p.display()))
        .collect();
    assert!(bad.is_empty(), "unlisted direct dependencies: {bad:?}");
}

fn all_manifests(meta: &Value) -> Vec<PathBuf> {
    meta["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .filter_map(|p| p["manifest_path"].as_str().map(PathBuf::from))
        .collect()
}

#[test]
fn planted_manifests_flag_every_unlisted_form() {
    const HEAD: &str = "[package]\nname = \"p\"\nversion = \"0.1.0\"\n[workspace]\n";
    let cases: [(&str, String, &str); 9] = [
        ("trailing", format!("{HEAD}[dependencies] # runtime\nreqwest = \"1\"\n"), "reqwest"),
        ("spaced", format!("{HEAD}[ dependencies ]\nreqwest = \"1\"\n"), "reqwest"),
        ("dotted_rename", format!("{HEAD}[dependencies]\nserde.package = \"reqwest\"\nserde.version = \"1\"\n"), "reqwest"),
        ("root_dotted", format!("dependencies.reqwest = \"1\"\n{HEAD}"), "reqwest"),
        ("workspace_rename", format!("{HEAD}[workspace.dependencies]\nserde = {{ package = \"reqwest\", version = \"1\" }}\n[dependencies]\nserde.workspace = true\n"), "reqwest"),
        ("dev", format!("{HEAD}[dev-dependencies]\nrenamed = {{ package = \"reqwest\", version = \"1\" }}\n"), "reqwest"),
        ("build", format!("{HEAD}[build-dependencies.tabled]\nversion = \"2\"\n"), "tabled"),
        ("target", format!("{HEAD}[target.'cfg(unix)'.dependencies]\nunix-only = \"1\"\n"), "unix-only"),
        ("target_table", format!("{HEAD}[target.'cfg(unix)'.dependencies.hidden]\npackage = \"hiddenpkg\"\nversion = \"1\"\n"), "hiddenpkg"),
    ];
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("planted");
    for (folder, text, want) in cases {
        let dir = base.join(folder);
        fs::create_dir_all(dir.join("src")).expect("planted dir");
        fs::write(dir.join("Cargo.toml"), text).expect("planted manifest");
        fs::write(dir.join("src/lib.rs"), "").expect("planted lib");
        let names: Vec<String> = unlisted(&metadata(&dir))
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        assert!(
            names.iter().any(|n| n == want),
            "{folder}: {want} not flagged, got {names:?}"
        );
    }
}
