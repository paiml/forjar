//! FJ-3605: GitHub Action generation falsification (asset naming).
//!
//! Split out of falsification_dist.rs, which is over the 500-line limit.
//!
//! Usage: cargo test --test falsification_group_02 falsification_dist_github_action

use forjar::core::types::{DistBinaryTarget, DistConfig};

// ============================================================================
// Helpers
// ============================================================================

fn minimal_dist() -> DistConfig {
    DistConfig {
        source: "github_release".into(),
        repo: "acme/tool".into(),
        binary: "mytool".into(),
        targets: vec![linux_gnu_x86(), darwin_aarch64()],
        install_dir: "/usr/local/bin".into(),
        install_dir_fallback: "~/.local/bin".into(),
        checksums: Some("SHA256SUMS".into()),
        checksum_algo: "sha256".into(),
        description: "A test tool".into(),
        homepage: "https://example.com".into(),
        license: "MIT".into(),
        maintainer: "Test Author".into(),
        version_cmd: Some("mytool --version".into()),
        latest_tag: true,
        post_install: None,
        homebrew: None,
        nix: None,
    }
}

fn linux_gnu_x86() -> DistBinaryTarget {
    DistBinaryTarget {
        os: "linux".into(),
        arch: "x86_64".into(),
        asset: "mytool-{version}-x86_64-unknown-linux-gnu.tar.gz".into(),
        libc: Some("gnu".into()),
    }
}

fn darwin_aarch64() -> DistBinaryTarget {
    DistBinaryTarget {
        os: "darwin".into(),
        arch: "aarch64".into(),
        asset: "mytool-{version}-aarch64-apple-darwin.tar.gz".into(),
        libc: None,
    }
}

// ============================================================================
// FJ-3605: GitHub Action — asset naming
// ============================================================================

#[test]
fn github_action_uses_the_declared_asset_name() {
    let mut dist = minimal_dist();
    dist.targets = vec![DistBinaryTarget {
        os: "linux".into(),
        arch: "x86_64".into(),
        asset: "mytool_{version}_linux_amd64.tar.gz".into(),
        libc: Some("gnu".into()),
    }];
    let action = forjar::cli::dist_generators_b::generate_github_action(&dist);
    assert!(
        action.contains("mytool_${VERSION_NUM}_linux_amd64.tar.gz"),
        "github action must download the declared asset name, got:\n{action}"
    );
    assert!(
        !action.contains("mytool-${VERSION_NUM}-${TARGET}.tar.gz"),
        "github action must not use the fixed asset pattern"
    );
}

/// Runs the generated install step's arch/asset section with bash and checks
/// that `{version}` expands to the real version (VERSION_NUM must be assigned
/// before the `case` that builds ASSET).
#[test]
fn github_action_asset_expands_version_when_run() {
    let mut dist = minimal_dist();
    dist.targets = vec![DistBinaryTarget {
        os: "linux".into(),
        arch: "x86_64".into(),
        asset: "mytool_{version}_linux_amd64.tar.gz".into(),
        libc: Some("gnu".into()),
    }];
    let action = forjar::cli::dist_generators_b::generate_github_action(&dist);
    let lines: Vec<&str> = action.lines().map(str::trim).collect();
    let start = lines
        .iter()
        .position(|l| *l == "fi")
        .expect("generated action has the latest-version block");
    let end = lines
        .iter()
        .position(|l| l.starts_with("curl -sSfL"))
        .expect("generated action has the download line");
    let body = lines[start + 1..end]
        .iter()
        .map(|l| l.replace("$(uname -m)", "x86_64"))
        .collect::<Vec<_>>()
        .join("\n");
    let script = format!("VERSION=v1.2.3\n{body}\nprintf '%s' \"$ASSET\"\n");
    let out = std::process::Command::new("bash")
        .args(["-c", &script])
        .output()
        .expect("bash runs");
    assert!(out.status.success(), "script failed:\n{script}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "mytool_1.2.3_linux_amd64.tar.gz",
        "ASSET must carry the version, script:\n{script}"
    );
}
