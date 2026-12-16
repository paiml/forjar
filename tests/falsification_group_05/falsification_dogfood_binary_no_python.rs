//! Falsification: `scripts/dogfood/lib/binary.sh` reads `target_directory` in pure
//! bash (paiml/forjar#2009). A fake `cargo` on PATH supplies `cargo metadata`.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

const BINARY_SH: &str = include_str!("../../scripts/dogfood/lib/binary.sh");
const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/dogfood/lib/binary.sh");

fn write_exec(path: &Path, body: &str) {
    std::fs::write(path, body).expect("write file");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

/// Runs binary.sh with a fake `cargo` whose `metadata` prints `metadata`
/// (`{TGT}` becomes the scratch target dir). Returns the output and that dir.
fn run_binary_sh(tag: &str, metadata: &str) -> (Output, String) {
    let root = std::env::temp_dir().join(format!("forjar-binpy-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (bin, tgt) = (root.join("bin"), root.join("tgt"));
    std::fs::create_dir_all(&bin).expect("mkdir bin");
    std::fs::create_dir_all(tgt.join("release")).expect("mkdir release");
    // The shim reports the version Cargo.toml declares, as binary.sh requires.
    let toml = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
    let toml = toml.expect("read Cargo.toml");
    let version = toml.lines().find_map(|l| l.strip_prefix("version = \""));
    let version = version.and_then(|v| v.split('"').next()).expect("version");
    write_exec(
        &tgt.join("release/forjar"),
        &format!("#!/bin/sh\necho \"forjar {version}\"\n"),
    );
    let tgt = tgt.display().to_string();
    let metadata = metadata.replace("{TGT}", &tgt);
    let cargo =
        format!("#!/bin/sh\n[ \"$1\" = metadata ] && printf '%s\\n' '{metadata}'\nexit 0\n");
    write_exec(&bin.join("cargo"), &cargo);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new("bash")
        .arg(SCRIPT)
        .env("PATH", path)
        .env_remove("FORJAR_DOGFOOD_BIN")
        .output()
        .expect("run binary.sh");
    let _ = std::fs::remove_dir_all(&root);
    (out, tgt)
}

fn assert_resolves(metadata: &str, tag: &str) {
    let (out, tgt) = run_binary_sh(tag, metadata);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(stdout, format!("{tgt}/release/forjar\n"));
}

#[test]
fn resolves_target_directory_without_python() {
    assert_resolves(r#"{"packages":[],"target_directory":"{TGT}"}"#, "plain");
}

#[test]
fn accepts_spaces_around_the_colon() {
    assert_resolves(r#"{"packages":[],"target_directory" : "{TGT}"}"#, "spaced");
}

#[test]
fn missing_target_directory_fails_and_names_the_binary_path() {
    let (out, _) = run_binary_sh("nokey", r#"{"packages":[]}"#);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected failure");
    assert!(stderr.contains("no release binary at"), "stderr: {stderr}");
    assert!(stderr.contains("/release/forjar"), "stderr: {stderr}");
}

/// A nested `target_directory` placed before the top-level key must not be
/// read as the top-level value: the script refuses rather than guess. The
/// nested value points at an executable, so a script that takes the first
/// match prints it and exits 0.
#[test]
fn refuses_nested_target_directory_before_the_top_level_one() {
    let metadata = r#"{"packages":[{"metadata":{"target_directory":"{TGT}"}}],"target_directory":"/nonexistent/top-level"}"#;
    let (out, _) = run_binary_sh("nested", metadata);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected failure");
    assert!(out.stdout.is_empty(), "printed: {:?}", out.stdout);
    assert!(stderr.contains("target_directory"), "stderr: {stderr}");
}

#[test]
fn binary_sh_contains_no_python3() {
    assert!(!BINARY_SH.contains("python3"));
}
