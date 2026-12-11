//! A pinned cargo `version:` converges only when the binary it installed reports
//! that version. The generated script runs under `bash`: cache hit and fresh install.

use super::package::*;
use super::tests_package::make_apt_resource;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const PIN_REGISTRY: &str =
    "[v1]\n\"pmat 3.48.0 (registry+https://github.com/rust-lang/crates.io-index)\" = [\"pmat\"]\n";

/// Fake `cargo install --root DIR`: DIR/bin/pmat reports REPORTED and is registered.
const FAKE_INSTALL: &str = r#"#!/bin/sh
root=; while [ $# -gt 0 ]; do [ "$1" = --root ] && root=$2; shift; done
[ -n "$root" ] || exit 0
mkdir -p "$root/bin"
printf '#!/bin/sh\necho "REPORTED"\n' > "$root/bin/pmat"; chmod +x "$root/bin/pmat"
printf '[v1]\n"pmat 3.48.0 (registry+https://github.com/rust-lang/crates.io-index)" = ["pmat"]\n' > "$root/.crates.toml"
"#;

fn pinned_apply(version: Option<&str>) -> String {
    let mut r = make_apt_resource(&["pmat"]);
    r.provider = Some("cargo".to_string());
    r.version = version.map(str::to_string);
    apply_script(&r)
}

fn write_exec(path: &Path, body: &str) {
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Apply the pinned script under `bash` in `root`. `cache` seeds an entry whose
/// binary reports it (None: no entry). Returns (succeeded, stderr, CARGO_HOME).
fn run_pinned(root: &Path, cache: Option<&str>, cargo: &str) -> (bool, String, PathBuf) {
    let cache_dir = root.join("cache");
    if let Some(reported) = cache {
        let entry = cache_dir.join(format!("pmat-3.48.0-{}", std::env::consts::ARCH));
        std::fs::create_dir_all(entry.join("bin")).unwrap();
        write_exec(
            &entry.join("bin/pmat"),
            &format!("#!/bin/sh\necho '{reported}'\n"),
        );
        std::fs::write(entry.join(".crates.toml"), PIN_REGISTRY).unwrap();
    }
    let fake_bin = root.join("fakebin");
    std::fs::create_dir_all(&fake_bin).unwrap();
    write_exec(&fake_bin.join("cargo"), cargo);
    // rustup creates $CARGO_HOME/bin on a real host; the install does not.
    let cargo_home = root.join("cargo-home");
    std::fs::create_dir_all(cargo_home.join("bin")).unwrap();
    let out = std::process::Command::new("bash")
        .arg("-c")
        .arg(pinned_apply(Some("3.48.0")))
        .env_remove("FORJAR_NO_CARGO_CACHE")
        .env("CARGO_HOME", &cargo_home)
        .env("FORJAR_CACHE_DIR", &cache_dir)
        .env("HOME", root)
        .env("PATH", format!("{}:/usr/bin:/bin", fake_bin.display()))
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        cargo_home,
    )
}

/// Cache hit: the seeded binary reports `reported`.
fn apply_from_cache(reported: &str) -> (bool, String, PathBuf, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (ok, err, home) = run_pinned(dir.path(), Some(reported), "#!/bin/sh\nexit 0\n");
    (ok, err, home, dir)
}

/// Cache miss: the fresh install writes a binary that reports `reported`.
fn apply_fresh(reported: &str) -> (bool, String, PathBuf, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (ok, err, home) = run_pinned(
        dir.path(),
        None,
        &FAKE_INSTALL.replace("REPORTED", reported),
    );
    (ok, err, home, dir)
}

/// RED before the fix: the apply exited 0 over a binary that reports 3.47.1.
#[test]
fn pin_readback_refuses_a_binary_that_reports_another_version() {
    let (ok, err, cargo_home, _dir) = apply_from_cache("pmat 3.47.1");
    assert!(!ok, "apply converged over a binary reporting 3.47.1: {err}");
    assert!(err.contains("reports the pinned version 3.48.0"), "{err}");
    assert!(
        !cargo_home.join(".crates.toml").exists(),
        "registry recorded 3.48.0"
    );
}

/// Regression guard: a binary that reports the pin still converges and registers.
#[test]
fn pin_readback_converges_when_the_binary_reports_the_pin() {
    let (ok, err, cargo_home, _dir) = apply_from_cache("pmat 3.48.0");
    assert!(ok, "{err}");
    assert!(cargo_home.join("bin").join("pmat").exists());
    assert!(cargo_home.join(".crates.toml").exists());
}

/// Cache miss: a fresh install whose binary reports 3.47.1 is refused before caching or registering.
#[test]
fn fresh_install_refuses_a_binary_that_reports_another_version() {
    let (ok, err, cargo_home, _dir) = apply_fresh("pmat 3.47.1");
    assert!(!ok, "fresh install converged over 3.47.1: {err}");
    assert!(err.contains("reports the pinned version 3.48.0"), "{err}");
    assert!(
        !cargo_home.join(".crates.toml").exists(),
        "registry recorded 3.48.0"
    );
}

/// Cache miss: a fresh install whose binary reports the pin converges and registers.
#[test]
fn fresh_install_converges_when_the_binary_reports_the_pin() {
    let (ok, err, cargo_home, _dir) = apply_fresh("pmat 3.48.0");
    assert!(ok, "{err}");
    assert!(cargo_home.join("bin").join("pmat").exists());
    assert!(cargo_home.join(".crates.toml").exists());
}

/// The pin must match as a whole token of the first output line.
#[test]
fn pin_readback_matches_the_pin_as_a_whole_token() {
    for (reported, accept) in [
        ("x 3.48.0-rc.1", false),
        ("x 3.48.0+build.5", false),
        ("x 3.48.01", false),
        ("x 13.48.0", false),
        ("x 3.47.1\nbuilt against 3.48.0", false),
        ("x 3.48.0", true),
        ("x v3.48.0", true),
    ] {
        let (ok, err, _, _dir) = apply_from_cache(reported);
        assert_eq!(ok, accept, "{reported:?}: {err}");
        if !accept {
            assert!(
                err.contains("reports the pinned version 3.48.0"),
                "{reported:?}: {err}"
            );
        }
    }
}

/// An unpinned crate declares no version to read back, so it gets no readback.
#[test]
fn unpinned_cargo_apply_has_no_pin_readback() {
    let s = pinned_apply(None);
    assert!(!s.contains("_fj_verify_pin \"$"), "{s}");
}

/// The readback is part of the generated script, so it must pass the purifier.
#[test]
fn pinned_cargo_apply_with_readback_passes_purifier() {
    let s = pinned_apply(Some("3.48.0"));
    crate::core::purifier::validate_script(&crate::transport::strip_data_payloads(&s))
        .unwrap_or_else(|e| panic!("purifier rejected the pinned apply: {e}\n{s}"));
}
