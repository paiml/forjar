//! A cargo package with a pinned `version:` converges only when the binary it
//! installed reports that version. Exit 0 from `cargo install` is not the
//! observable: a binary that reports another version must fail the apply, and
//! the crates registry must not record a version the binary does not report.
//!
//! The script is run for real under `bash`, on the cache-hit path, which
//! installs a binary without a compile. The cache entry's binary is the thing
//! under test: it reports whatever the test says it reports.

use super::package::*;
use super::tests_package::make_apt_resource;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const PIN_REGISTRY: &str =
    "[v1]\n\"pmat 3.48.0 (registry+https://github.com/rust-lang/crates.io-index)\" = [\"pmat\"]\n";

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

/// Run the pinned apply under `bash` with a cache entry for `pmat 3.48.0` whose
/// binary reports `reported`. Returns (succeeded, stderr, CARGO_HOME). The
/// `TempDir` is returned too: dropping it deletes the CARGO_HOME under test.
fn apply_from_cache(reported: &str) -> (bool, String, PathBuf, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let root = root.as_path();
    let cache = root.join("cache");
    let entry = cache.join(format!("pmat-3.48.0-{}", std::env::consts::ARCH));
    std::fs::create_dir_all(entry.join("bin")).unwrap();
    write_exec(
        &entry.join("bin").join("pmat"),
        &format!("#!/bin/sh\necho '{reported}'\n"),
    );
    std::fs::write(entry.join(".crates.toml"), PIN_REGISTRY).unwrap();
    let fake_bin = root.join("fakebin");
    std::fs::create_dir_all(&fake_bin).unwrap();
    write_exec(&fake_bin.join("cargo"), "#!/bin/sh\nexit 0\n");
    // rustup creates $CARGO_HOME/bin on a real host; the install does not.
    let cargo_home = root.join("cargo-home");
    std::fs::create_dir_all(cargo_home.join("bin")).unwrap();
    let out = std::process::Command::new("bash")
        .arg("-c")
        .arg(pinned_apply(Some("3.48.0")))
        .env_remove("FORJAR_NO_CARGO_CACHE")
        .env("CARGO_HOME", &cargo_home)
        .env("FORJAR_CACHE_DIR", &cache)
        .env("HOME", root)
        .env("PATH", format!("{}:/usr/bin:/bin", fake_bin.display()))
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        cargo_home,
        dir,
    )
}

/// RED before the fix: the apply exited 0 over a binary that reports 3.47.1.
#[test]
fn pin_readback_refuses_a_binary_that_reports_another_version() {
    let (ok, err, cargo_home, _dir) = apply_from_cache("pmat 3.47.1");
    assert!(!ok, "apply converged over a binary reporting 3.47.1: {err}");
    assert!(err.contains("reports the pinned version 3.48.0"), "{err}");
    assert!(
        !cargo_home.join(".crates.toml").exists(),
        "the registry must not record 3.48.0 for a binary that reports 3.47.1"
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

/// The pin must match as a whole token of the first output line: a pre-release,
/// build-metadata, longer or superset token, or a pin named on line 2, is refused.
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

/// The readback is part of the generated script, so it must pass the purifier
/// like every other line the executor runs.
#[test]
fn pinned_cargo_apply_with_readback_passes_purifier() {
    let s = pinned_apply(Some("3.48.0"));
    crate::core::purifier::validate_script(&crate::transport::strip_data_payloads(&s))
        .unwrap_or_else(|e| panic!("purifier rejected the pinned apply: {e}\n{s}"));
}
