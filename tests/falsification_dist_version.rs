//! #1478: rpm/deb packaging falsification for the `--version` value.
//!
//! Split out of falsification_dist.rs, which is over the 500-line limit.

// ============================================================================
// #1478: rpm/deb carry the --version value, not the VERSION placeholder
// ============================================================================

/// `forjar dist --rpm --deb --version v1.4.3` writes the release version
/// into the spec `Version:` line and debian/control `Version:` line.
#[test]
fn rpm_and_deb_use_the_requested_version() {
    use std::process::Command;

    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("forjar.yaml");
    std::fs::write(
        &cfg,
        "version: \"1.0\"\nname: t\nmachines:\n  local:\n    hostname: l\n    addr: localhost\n    user: root\nresources: {}\ndist:\n  source: github_release\n  repo: acme/tool\n  binary: mytool\n  targets:\n    - os: linux\n      arch: x86_64\n      asset: \"mytool-{version}-x86_64-unknown-linux-gnu.tar.gz\"\n  install_dir: /usr/local/bin\n",
    )
    .unwrap();
    let out = dir.path().join("out");

    let status = Command::new(env!("CARGO_BIN_EXE_forjar"))
        .args([
            "dist",
            "--rpm",
            "--deb",
            "--version",
            "v1.4.3",
            "--output-dir",
        ])
        .arg(&out)
        .arg("-f")
        .arg(&cfg)
        .status()
        .unwrap();
    assert!(status.success(), "forjar dist exited with {status}");

    let spec = std::fs::read_to_string(out.join("mytool.spec")).unwrap();
    assert!(
        spec.lines().any(|l| l == "Version: 1.4.3"),
        "spec must carry `Version: 1.4.3`, got:\n{spec}"
    );
    let control = std::fs::read_to_string(out.join("debian").join("control")).unwrap();
    assert!(
        control.lines().any(|l| l == "Version: 1.4.3-1"),
        "debian/control must carry `Version: 1.4.3-1`, got:\n{control}"
    );
}
