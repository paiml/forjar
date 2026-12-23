//! Dependency allowlist: every direct dependency of every `forjar-arbiter*` crate must be
//! on the list. Names come from `cargo metadata`, so every table, target, rename and
//! workspace-inherited dependency is read with its real package name.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const ALLOWED: &[&str] = &["forjar-contracts-macros", "serde", "serde_json"];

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

/// What the browser page crate may use on top of [`ALLOWED`]. No other crate may.
const PAGE_CRATE: &str = "forjar-arbiter-web";
const PAGE_ALSO: &[&str] = &[
    "aprender-present-lib",
    "forjar-arbiter",
    "js-sys",
    "web-sys",
];
/// What the page crate may use as a dev-dependency only.
const PAGE_TESTS_ONLY: &[&str] = &["aprender-test-lib"];

/// Every package's manifest path with each unlisted direct dependency's real name.
fn unlisted(meta: &Value) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for pkg in meta["packages"].as_array().expect("packages") {
        let path = PathBuf::from(pkg["manifest_path"].as_str().expect("manifest_path"));
        let page = pkg["name"] == PAGE_CRATE;
        for dep in pkg["dependencies"].as_array().expect("dependencies") {
            let name = dep["name"].as_str().expect("name");
            let tests = dep["kind"] == "dev" && PAGE_TESTS_ONLY.contains(&name);
            if !(ALLOWED.contains(&name) || page && (PAGE_ALSO.contains(&name) || tests)) {
                out.push((path.clone(), name.to_string()));
            }
        }
    }
    out
}

/// The unlisted dependencies of a crate that is its own workspace, read from its own
/// metadata. A folder that belongs to no listed workspace and is not its own is refused.
fn own_workspace_unlisted(folder: &Path) -> Vec<(PathBuf, String)> {
    let meta = metadata(folder);
    let root = meta["workspace_root"].as_str().expect("workspace_root");
    assert_eq!(
        fs::canonicalize(root).expect("canonical root"),
        fs::canonicalize(folder).expect("canonical folder"),
        "{} is not in cargo metadata",
        folder.display()
    );
    unlisted(&meta)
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
    let mut own = Vec::new();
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
        if !found {
            own.extend(own_workspace_unlisted(&folder));
        }
    }
    assert!(checked >= 1, "no forjar-arbiter manifest was read");
    let bad: Vec<String> = unlisted(&meta)
        .into_iter()
        .chain(own)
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

#[test]
fn a_crate_with_its_own_workspace_is_still_held_to_the_list() {
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("planted-own");
    let cases = [
        (
            "forjar-arbiter-web",
            "js-sys = \"0.3\"\nreqwest = \"1\"\n",
            "reqwest",
        ),
        ("forjar-arbiter-other", "js-sys = \"0.3\"\n", "js-sys"),
        (
            "forjar-arbiter-web",
            "aprender-test-lib = \"1\"\n",
            "aprender-test-lib",
        ),
        (
            "forjar-arbiter-web",
            "[build-dependencies]\naprender-test-lib = \"1\"\n",
            "aprender-test-lib",
        ),
        (
            "forjar-arbiter-other",
            "[dev-dependencies]\naprender-test-lib = \"1\"\n",
            "aprender-test-lib",
        ),
        (
            "forjar-arbiter-other",
            "forjar-arbiter = \"0.1\"\n",
            "forjar-arbiter",
        ),
    ];
    // Every name the page crate may add is refused under any other crate name.
    let others = PAGE_ALSO.iter().map(|dep| {
        let deps = format!("{dep} = \"1\"\n");
        ("forjar-arbiter-other", deps, *dep)
    });
    let cases = cases.map(|(name, deps, want)| (name, deps.to_string(), want));
    for (at, (name, deps, want)) in cases.into_iter().chain(others).enumerate() {
        let dir = base.join(format!("{at}")).join(name);
        fs::create_dir_all(dir.join("src")).expect("planted dir");
        let text = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n[workspace]\n[dependencies]\n{deps}"
        );
        fs::write(dir.join("Cargo.toml"), text).expect("planted manifest");
        fs::write(dir.join("src/lib.rs"), "").expect("planted lib");
        let names: Vec<String> = own_workspace_unlisted(&dir)
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        assert_eq!(names, [want], "{name}");
    }
}

#[test]
#[should_panic(expected = "is not in cargo metadata")]
fn a_folder_that_is_no_workspace_of_its_own_is_refused() {
    let outer = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("planted-outsider");
    let inner = outer.join("forjar-arbiter-web");
    fs::create_dir_all(inner.join("src")).expect("planted dir");
    let members = "[workspace]\nmembers = [\"forjar-arbiter-web\"]\n";
    fs::write(outer.join("Cargo.toml"), members).expect("outer manifest");
    let text = "[package]\nname = \"forjar-arbiter-web\"\nversion = \"0.1.0\"\n";
    fs::write(inner.join("Cargo.toml"), text).expect("inner manifest");
    fs::write(inner.join("src/lib.rs"), "").expect("planted lib");
    own_workspace_unlisted(&inner);
}
