//! A pinned cargo `version:` converges only when the binary it installed reports that version.

use super::package::*;
use super::tests_package::make_apt_resource;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const PIN_REGISTRY: &str =
    "[v1]\n\"pmat 3.48.0 (registry+https://github.com/rust-lang/crates.io-index)\" = [\"pmat\"]\n";

/// Fake `cargo install --root DIR`: the installed copy reports REPORTED, the staged one `$FAKE_STAGED`.
const FAKE_INSTALL: &str = r#"#!/bin/sh
root=; while [ $# -gt 0 ]; do [ "$1" = --root ] && root=$2; shift; done; [ -n "$root" ] || exit 0
mkdir -p "$root/bin"
printf '%s\n' '#!/bin/sh' 'case "$0" in */cargo-home/*) echo "REPORTED";; *) echo "$FAKE_STAGED";; esac' > "$root/bin/pmat"
chmod +x "$root/bin/pmat"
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

/// Runs the pinned apply under `bash`. `cached`: a seeded entry reports `reported`; else fake `cargo` stages `staged`.
fn run_pinned(cached: bool, reported: &str, staged: &str) -> (bool, String, PathBuf, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cache_dir = root.join("cache");
    let cargo = if cached {
        let entry = cache_dir.join(format!("pmat-3.48.0-{}", std::env::consts::ARCH));
        std::fs::create_dir_all(entry.join("bin")).unwrap();
        let bin = entry.join("bin/pmat");
        write_exec(&bin, &format!("#!/bin/sh\necho '{reported}'\n"));
        std::fs::write(entry.join(".crates.toml"), PIN_REGISTRY).unwrap();
        "#!/bin/sh\nexit 0\n".to_string()
    } else {
        FAKE_INSTALL.replace("REPORTED", reported)
    };
    let fake_bin = root.join("fakebin");
    std::fs::create_dir_all(&fake_bin).unwrap();
    write_exec(&fake_bin.join("cargo"), &cargo);
    let cargo_home = root.join("cargo-home");
    std::fs::create_dir_all(cargo_home.join("bin")).unwrap();
    let out = std::process::Command::new("bash")
        .arg("-c")
        .arg(pinned_apply(Some("3.48.0")))
        .env_remove("FORJAR_NO_CARGO_CACHE")
        .env("CARGO_HOME", &cargo_home)
        .env("FORJAR_CACHE_DIR", &cache_dir)
        .env("HOME", root)
        .env("FAKE_STAGED", staged)
        .env("PATH", format!("{}:/usr/bin:/bin", fake_bin.display()))
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), err, cargo_home, dir)
}

/// Rows: (cache entry present, reported, must converge); the registry records the pin iff it converges.
#[test]
fn readback_matches_the_pin_as_a_whole_token_on_both_paths() {
    for (cached, reported, accept) in [
        (true, "x 3.47.1", false),
        (true, "x 3.48.0-rc.1", false),
        (true, "x 3.48.01", false),
        (true, "x 13.48.0", false),
        (true, "x 3.47.1\nbuilt against 3.48.0", false),
        (true, "x 3.48.0", true),
        (true, "x v3.48.0", true),
        (false, "x 3.47.1", false),
        (false, "x 3.48.0", true),
    ] {
        let (ok, err, cargo_home, _dir) = run_pinned(cached, reported, "x 3.48.0");
        let registered = cargo_home.join(".crates.toml").exists();
        assert_eq!((ok, registered), (accept, accept), "{reported:?}: {err}");
        assert!(
            accept || err.contains("reports the pinned version"),
            "{reported:?}: {err}"
        );
    }
}
#[test]
fn staged_readback_refuses_a_wrong_version() {
    let (ok, err, ..) = run_pinned(false, "x 3.48.0", "x 3.47.1");
    assert!(!ok && err.contains("reports the pinned version"), "{err}");
}

/// Path install (`source:`) pinned to 3.48.0. The staged binary reports `staged`, the installed one `reported`.
/// The fixture does NOT pre-create `cargo-home/bin`: the arm must create it itself.
fn run_path_pinned(reported: &str, staged: &str) -> (bool, String, PathBuf, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let fake_bin = root.join("fakebin");
    std::fs::create_dir_all(&fake_bin).unwrap();
    write_exec(
        &fake_bin.join("cargo"),
        &FAKE_INSTALL.replace("REPORTED", reported),
    );
    let cargo_home = root.join("cargo-home");
    let mut r = make_apt_resource(&["pmat"]);
    r.provider = Some("cargo".to_string());
    r.version = Some("3.48.0".to_string());
    r.source = Some("/src/pmat".to_string());
    let out = std::process::Command::new("bash")
        .arg("-c")
        .arg(apply_script(&r))
        .env("CARGO_HOME", &cargo_home)
        .env("HOME", root)
        .env("FAKE_STAGED", staged)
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

#[test]
fn path_install_readback_refuses_a_wrong_version() {
    // Staged binary reports 3.47.1: refuse before anything is placed.
    let (ok, err, ..) = run_path_pinned("x 3.48.0", "x 3.47.1");
    assert!(!ok && err.contains("reports the pinned version"), "{err}");
    // Staged right, installed copy reports 3.47.1: refuse at the installed-side readback.
    let (ok, err, ..) = run_path_pinned("x 3.47.1", "x 3.48.0");
    assert!(!ok && err.contains("reports the pinned version"), "{err}");
    // Both report 3.48.0: converges, and the arm created the bin dir it installs into.
    let (ok, err, cargo_home, _dir) = run_path_pinned("x 3.48.0", "x 3.48.0");
    assert!(ok, "{err}");
    assert!(cargo_home.join("bin/pmat").is_file(), "{err}");
}

#[test]
fn pinned_cargo_apply_with_readback_passes_purifier() {
    let s = pinned_apply(Some("3.48.0"));
    crate::core::purifier::validate_script(&crate::transport::strip_data_payloads(&s))
        .unwrap_or_else(|e| panic!("purifier rejected the pinned apply: {e}\n{s}"));
}
