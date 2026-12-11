//! A pinned cargo `version:` converges only when the binary it installed reports that version.

use super::package::*;
use super::tests_package::make_apt_resource;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const PIN_REGISTRY: &str =
    "[v1]\n\"pmat 3.48.0 (registry+https://github.com/rust-lang/crates.io-index)\" = [\"pmat\"]\n";

/// Fake `cargo install --root DIR`: the installed copy reports REPORTED, the staged one 3.48.0.
const FAKE_INSTALL: &str = r#"#!/bin/sh
root=; while [ $# -gt 0 ]; do [ "$1" = --root ] && root=$2; shift; done; [ -n "$root" ] || exit 0
mkdir -p "$root/bin"
printf '%s\n' '#!/bin/sh' 'case "$0" in */cargo-home/*) echo "REPORTED";; *) echo "pmat 3.48.0";; esac' > "$root/bin/pmat"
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

/// Apply the pinned script under `bash`. `cached` seeds an entry reporting `reported`;
/// otherwise the fake `cargo` installs one. Returns (ok, stderr, CARGO_HOME, TempDir).
fn run_pinned(cached: bool, reported: &str) -> (bool, String, PathBuf, tempfile::TempDir) {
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
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), err, cargo_home, dir)
}

/// Rows: (cache entry present, what the binary reports, must converge). The registry
/// records the pin exactly when the apply converges.
#[test]
fn readback_matches_the_pin_as_a_whole_token_on_both_paths() {
    for (cached, reported, accept) in [
        (true, "x 3.47.1", false),
        (true, "x 3.48.0-rc.1", false),
        (true, "x 3.48.0+build.5", false),
        (true, "x 3.48.01", false),
        (true, "x 13.48.0", false),
        (true, "x 3.47.1\nbuilt against 3.48.0", false),
        (true, "x 3.48.0", true),
        (true, "x v3.48.0", true),
        // Cache miss: the installed copy reports 3.47.1 (refused) or 3.48.0 (converges).
        (false, "x 3.47.1", false),
        (false, "x 3.48.0", true),
    ] {
        let (ok, err, cargo_home, _dir) = run_pinned(cached, reported);
        let registered = cargo_home.join(".crates.toml").exists();
        assert_eq!((ok, registered), (accept, accept), "{reported:?}: {err}");
        assert!(
            accept || err.contains("reports the pinned version"),
            "{reported:?}: {err}"
        );
    }
}

/// The readback is part of the generated script, so it must pass the purifier.
#[test]
fn pinned_cargo_apply_with_readback_passes_purifier() {
    let s = pinned_apply(Some("3.48.0"));
    crate::core::purifier::validate_script(&crate::transport::strip_data_payloads(&s))
        .unwrap_or_else(|e| panic!("purifier rejected the pinned apply: {e}\n{s}"));
}
