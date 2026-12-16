//! FJ-3606: Debian control Architecture follows the linux targets (#1479).
//!
//! Split out of falsification_dist.rs to keep that file under the 500-line
//! file-health limit. Test bodies are unchanged.
//!
//! Usage: cargo test --test falsification_group_02 falsification_dist_deb_arch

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
// FJ-3606: Debian control Architecture follows the linux targets (#1479)
// ============================================================================

#[test]
fn deb_architecture_follows_an_arm64_only_target() {
    let mut dist = minimal_dist();
    dist.targets = vec![DistBinaryTarget {
        os: "linux".into(),
        arch: "aarch64".into(),
        asset: "mytool-{version}-aarch64-unknown-linux-gnu.tar.gz".into(),
        libc: Some("gnu".into()),
    }];
    let dir = tempfile::tempdir().expect("tempdir");
    forjar::cli::dist_generators_b::generate_deb(&dist, dir.path()).expect("generate_deb");
    let control = std::fs::read_to_string(dir.path().join("control")).expect("read control");
    assert!(
        control.contains("Architecture: arm64\n"),
        "arm64-only config must produce Architecture: arm64, got:\n{control}"
    );
    assert!(
        !control.contains("Architecture: amd64"),
        "arm64-only config must not claim amd64, got:\n{control}"
    );
}

#[test]
fn deb_architecture_stays_amd64_for_an_x86_64_target() {
    let dist = minimal_dist();
    let dir = tempfile::tempdir().expect("tempdir");
    forjar::cli::dist_generators_b::generate_deb(&dist, dir.path()).expect("generate_deb");
    let control = std::fs::read_to_string(dir.path().join("control")).expect("read control");
    assert!(
        control.contains("Architecture: amd64\n"),
        "x86_64 config must keep Architecture: amd64, got:\n{control}"
    );
}

#[test]
fn deb_architecture_defaults_to_amd64_without_linux_targets() {
    let mut dist = minimal_dist();
    dist.targets = vec![darwin_aarch64()];
    let dir = tempfile::tempdir().expect("tempdir");
    forjar::cli::dist_generators_b::generate_deb(&dist, dir.path()).expect("generate_deb");
    let control = std::fs::read_to_string(dir.path().join("control")).expect("read control");
    assert!(
        control.contains("Architecture: amd64\n"),
        "no linux target must keep the amd64 default, got:\n{control}"
    );
}
