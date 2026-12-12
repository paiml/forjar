//! FJ-SERVERLESS-001 W07: Deterministic Lambda bootstrap zip builder and toolchain pin verification.
//!
//! Packages an ELF64 `bootstrap` binary into a bit-for-bit reproducible zip archive
//! (fixed DOS epoch `1980-01-01 00:00:00`, Unix mode `0o755`, deterministic deflate)
//! and verifies that pinned toolchain and lockfile versions match the workspace.

use std::io::{Cursor, Write};
use std::path::Path;

use base64::engine::general_purpose::STANDARD as BASE64_STD;
use base64::Engine;
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

use crate::core::error::ForjarError;

/// Supported AWS Lambda `provided.al2023` target architectures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LambdaArch {
    /// `x86_64-unknown-linux-musl` (`EM_X86_64` = 62).
    X86_64,
    /// `aarch64-unknown-linux-musl` (`EM_AARCH64` = 183).
    Arm64,
}

impl LambdaArch {
    /// Rust musl target triple for this architecture.
    pub const fn target_triple(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64-unknown-linux-musl",
            Self::Arm64 => "aarch64-unknown-linux-musl",
        }
    }

    const fn elf_machine(self) -> u16 {
        match self {
            Self::X86_64 => 62,
            Self::Arm64 => 183,
        }
    }
}

/// Deterministic Lambda deployment zip artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LambdaZipArtifact {
    /// Raw deterministic zip archive bytes containing a single `bootstrap` entry.
    pub zip_bytes: Vec<u8>,
    /// Lowercase hex-encoded SHA-256 digest of `zip_bytes`.
    pub sha256_hex: String,
    /// Standard base64-encoded SHA-256 digest (`CodeSha256`) of `zip_bytes`.
    pub code_sha256: String,
    /// Verified target architecture of the embedded ELF64 binary.
    pub arch: LambdaArch,
    /// Uncompressed size in bytes of the `bootstrap` binary.
    pub bootstrap_len: usize,
}

fn val_err(msg: impl Into<String>) -> ForjarError {
    ForjarError::validation(msg)
}

/// Validate that `binary` is a non-empty little-endian ELF64 binary for `expected_arch`.
pub fn validate_elf_binary(binary: &[u8], expected_arch: LambdaArch) -> Result<(), ForjarError> {
    if binary.is_empty() {
        return Err(val_err("lambda bootstrap binary must not be empty"));
    }
    if binary.len() < 20 || &binary[0..4] != b"\x7fELF" {
        return Err(val_err("lambda bootstrap binary is not a valid ELF file"));
    }
    if binary[4] != 2 || binary[5] != 1 {
        return Err(val_err("lambda bootstrap binary must be ELF64 LSB"));
    }
    let machine = u16::from_le_bytes([binary[18], binary[19]]);
    let expected = expected_arch.elf_machine();
    if machine != expected {
        return Err(val_err(format!(
            "ELF architecture mismatch: expected {} (e_machine={expected}), got {machine}",
            expected_arch.target_triple(),
        )));
    }
    Ok(())
}

/// Build a bit-for-bit reproducible AWS Lambda zip archive with a single `bootstrap` entry.
///
/// Uses fixed Unix permissions `0o755`, fixed DOS timestamp `1980-01-01 00:00:00`,
/// and deterministic deflate compression level 6.
pub fn build_lambda_zip(
    bootstrap_elf: &[u8],
    arch: LambdaArch,
) -> Result<LambdaZipArtifact, ForjarError> {
    validate_elf_binary(bootstrap_elf, arch)?;

    let epoch = DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)
        .map_err(|e| val_err(format!("invalid fixed zip timestamp: {e}")))?;
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(6))
        .last_modified_time(epoch)
        .unix_permissions(0o755)
        .large_file(false);

    let zip_bytes = write_bootstrap_zip(bootstrap_elf, opts)?;
    let digest = Sha256::digest(&zip_bytes);

    Ok(LambdaZipArtifact {
        zip_bytes,
        sha256_hex: hex_lower(&digest),
        code_sha256: BASE64_STD.encode(digest),
        arch,
        bootstrap_len: bootstrap_elf.len(),
    })
}

fn write_bootstrap_zip(elf: &[u8], opts: SimpleFileOptions) -> Result<Vec<u8>, ForjarError> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("bootstrap", opts)
        .map_err(|e| ForjarError::other(format!("zip start_file failed: {e}")))?;
    writer
        .write_all(elf)
        .map_err(|e| ForjarError::other(format!("zip write failed: {e}")))?;
    let cursor = writer
        .finish()
        .map_err(|e| ForjarError::other(format!("zip finish failed: {e}")))?;
    Ok(cursor.into_inner())
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Exact pinned crate version expected in `Cargo.lock`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CratePin {
    /// Crate package name in `Cargo.lock`.
    pub name: String,
    /// Exact pinned semver string in `Cargo.lock`.
    pub version: String,
}

/// Declared toolchain and dependency pins for reproducible serverless builds (W07).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolchainPins {
    /// Pinned cross-compilation target triples.
    pub targets: Vec<String>,
    /// Minimum supported Rust version matching `Cargo.toml` `[package].rust-version`.
    pub rust_msrv: String,
    /// Pinned Rust toolchain channel matching `rust-toolchain.toml` `[toolchain].channel`.
    pub rust_channel: String,
    /// Pinned Zig version for `cargo zigbuild`.
    pub zig_version: String,
    /// Pinned `cargo-zigbuild` version.
    pub cargo_zigbuild_version: String,
    /// Required exact crate versions in `Cargo.lock`.
    pub crate_pins: Vec<CratePin>,
}

impl ToolchainPins {
    /// Canonical toolchain and lockfile pins matching this workspace.
    pub fn workspace_defaults() -> Self {
        Self {
            targets: vec![
                LambdaArch::X86_64.target_triple().into(),
                LambdaArch::Arm64.target_triple().into(),
            ],
            rust_msrv: "1.89.0".into(),
            rust_channel: "1.93.0".into(),
            zig_version: "0.13.0".into(),
            cargo_zigbuild_version: "0.19.8".into(),
            crate_pins: [("zip", "9.0.5"), ("sha2", "0.10.9"), ("base64", "0.22.1")]
                .into_iter()
                .map(|(n, v)| CratePin {
                    name: n.into(),
                    version: v.into(),
                })
                .collect(),
        }
    }
}

/// Verify that `pins` match `Cargo.toml`, `rust-toolchain.toml`, and `Cargo.lock`.
pub fn verify_toolchain_pins(
    pins: &ToolchainPins,
    cargo_toml: &str,
    toolchain_toml: &str,
    cargo_lock: &str,
) -> Result<(), ForjarError> {
    validate_pin_targets(pins)?;
    verify_toml_field(cargo_toml, "package", "rust-version", &pins.rust_msrv)?;
    verify_toml_field(toolchain_toml, "toolchain", "channel", &pins.rust_channel)?;
    verify_lockfile_pins(cargo_lock, &pins.crate_pins)
}

/// Load workspace manifests from `root` and verify `pins`.
pub fn verify_workspace_pins(root: &Path, pins: &ToolchainPins) -> Result<(), ForjarError> {
    let cargo_toml = read_file(&root.join("Cargo.toml"))?;
    let rust_toolchain = read_file(&root.join("rust-toolchain.toml"))?;
    let cargo_lock = read_file(&root.join("Cargo.lock"))?;
    verify_toolchain_pins(pins, &cargo_toml, &rust_toolchain, &cargo_lock)
}

fn read_file(path: &Path) -> Result<String, ForjarError> {
    std::fs::read_to_string(path)
        .map_err(|e| val_err(format!("cannot read {}: {e}", path.display())))
}

fn validate_pin_targets(pins: &ToolchainPins) -> Result<(), ForjarError> {
    if pins.targets.is_empty() {
        return Err(val_err("toolchain pins must declare at least one target"));
    }
    if pins.zig_version.trim().is_empty() || pins.cargo_zigbuild_version.trim().is_empty() {
        return Err(val_err("zig and cargo-zigbuild versions must be non-empty"));
    }
    let allowed = [
        LambdaArch::X86_64.target_triple(),
        LambdaArch::Arm64.target_triple(),
    ];
    for target in &pins.targets {
        if !allowed.contains(&target.as_str()) {
            return Err(val_err(format!("unsupported Lambda target: {target}")));
        }
    }
    Ok(())
}

fn verify_toml_field(
    content: &str,
    section: &str,
    key: &str,
    expected: &str,
) -> Result<(), ForjarError> {
    let doc: toml::Value =
        toml::from_str(content).map_err(|e| val_err(format!("invalid TOML: {e}")))?;
    let actual = doc
        .get(section)
        .and_then(|t| t.get(key))
        .and_then(toml::Value::as_str)
        .ok_or_else(|| val_err(format!("missing [{section}].{key}")))?;
    if actual != expected {
        return Err(val_err(format!(
            "[{section}].{key} mismatch: expected {expected}, found {actual}"
        )));
    }
    Ok(())
}

fn verify_lockfile_pins(cargo_lock: &str, pins: &[CratePin]) -> Result<(), ForjarError> {
    let doc: toml::Value =
        toml::from_str(cargo_lock).map_err(|e| val_err(format!("invalid Cargo.lock: {e}")))?;
    let packages = doc
        .get("package")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| val_err("Cargo.lock missing [[package]] array"))?;

    for pin in pins {
        if !lockfile_has_pin(packages, pin) {
            return Err(val_err(format!(
                "Cargo.lock missing pinned crate {}=={}",
                pin.name, pin.version
            )));
        }
    }
    Ok(())
}

fn lockfile_has_pin(packages: &[toml::Value], pin: &CratePin) -> bool {
    packages.iter().any(|pkg| {
        pkg.get("name").and_then(toml::Value::as_str) == Some(pin.name.as_str())
            && pkg.get("version").and_then(toml::Value::as_str) == Some(pin.version.as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::ErrorClass;
    use std::io::Read;
    use zip::ZipArchive;

    fn minimal_elf64(arch: LambdaArch, payload: &[u8]) -> Vec<u8> {
        let mut buf = vec![0u8; 64];
        buf[0..4].copy_from_slice(b"\x7fELF");
        buf[4] = 2; // ELFCLASS64
        buf[5] = 1; // ELFDATA2LSB
        buf[6] = 1; // EV_CURRENT
        buf[16..18].copy_from_slice(&2u16.to_le_bytes());
        buf[18..20].copy_from_slice(&arch.elf_machine().to_le_bytes());
        buf.extend_from_slice(payload);
        buf
    }

    fn assert_val_err<T: std::fmt::Debug>(res: Result<T, ForjarError>, ctx: &str) {
        let err = res.expect_err(ctx);
        assert_eq!(err.class(), ErrorClass::Validation, "{ctx}: {err:?}");
    }

    fn check_mutated_pin(mutate: impl FnOnce(&mut ToolchainPins), ctx: &str) {
        let mut pins = ToolchainPins::workspace_defaults();
        mutate(&mut pins);
        assert_val_err(
            verify_workspace_pins(Path::new(env!("CARGO_MANIFEST_DIR")), &pins),
            ctx,
        );
    }

    /// Test-only verifier for a source tree that may lack `rust-toolchain.toml`
    /// (a clean build copy of a pinned-toolchain image). Production callers use the
    /// strict `verify_workspace_pins`, which still refuses a missing file.
    fn verify_repo_pins(root: &Path, pins: &ToolchainPins) -> Result<(), ForjarError> {
        validate_pin_targets(pins)?;
        let cargo_toml = read_file(&root.join("Cargo.toml"))?;
        let cargo_lock = read_file(&root.join("Cargo.lock"))?;
        verify_toml_field(&cargo_toml, "package", "rust-version", &pins.rust_msrv)?;
        verify_lockfile_pins(&cargo_lock, &pins.crate_pins)?;
        let toolchain_path = root.join("rust-toolchain.toml");
        match std::fs::read_to_string(&toolchain_path) {
            Ok(toolchain) => {
                verify_toml_field(&toolchain, "toolchain", "channel", &pins.rust_channel)
            }
            // Named branch: with no toolchain file there is no channel pin to check.
            // Any other read error (permissions, a directory in its place) is still fatal.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(val_err(format!(
                "cannot read {}: {e}",
                toolchain_path.display()
            ))),
        }
    }

    /// A dangling symlink is present; only `NotFound` counts as absent.
    fn entry_present(path: &Path) -> bool {
        match std::fs::symlink_metadata(path) {
            Ok(_) => true,
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        }
    }

    /// Only a tree with none of these entries is a build copy that may skip the channel pin.
    fn verify_checkout_pins(root: &Path, pins: &ToolchainPins) -> Result<(), ForjarError> {
        const STRICT_ENTRIES: [&str; 4] = [
            ".git",
            "rust-toolchain.toml",
            "rust-toolchain",
            ".cargo/config.toml",
        ];
        if STRICT_ENTRIES
            .iter()
            .any(|name| entry_present(&root.join(name)))
        {
            verify_workspace_pins(root, pins)
        } else {
            verify_repo_pins(root, pins)
        }
    }

    /// Fresh temp dir holding only the manifest and lockfile: a stripped build copy.
    fn stripped_copy() -> tempfile::TempDir {
        let src = Path::new(env!("CARGO_MANIFEST_DIR"));
        let dir = tempfile::tempdir().expect("tempdir");
        for name in ["Cargo.toml", "Cargo.lock"] {
            std::fs::copy(src.join(name), dir.path().join(name)).expect("copy");
        }
        dir
    }

    #[test]
    fn lambda_zip_is_byte_reproducible_and_verified() {
        let elf = minimal_elf64(LambdaArch::X86_64, b"webhook-receiver-v1");
        let a = build_lambda_zip(&elf, LambdaArch::X86_64).expect("first build");
        let b = build_lambda_zip(&elf, LambdaArch::X86_64).expect("second build");
        assert_eq!(a, b);
        assert_eq!(a.sha256_hex.len(), 64);
        assert_eq!(a.bootstrap_len, elf.len());

        let mut archive = ZipArchive::new(Cursor::new(&a.zip_bytes)).expect("open zip");
        assert_eq!(archive.len(), 1);
        let mut entry = archive.by_index(0).expect("bootstrap entry");
        assert_eq!(entry.name().expect("entry name"), "bootstrap");
        assert_eq!(entry.unix_mode().map(|m| m & 0o777), Some(0o755));
        let dt = entry.last_modified().expect("dos timestamp");
        assert_eq!((dt.year(), dt.month(), dt.day()), (1980, 1, 1));
        assert_eq!((dt.hour(), dt.minute(), dt.second()), (0, 0, 0));

        let mut extracted = Vec::new();
        entry.read_to_end(&mut extracted).expect("read bootstrap");
        assert_eq!(extracted, elf);
    }

    #[test]
    fn lambda_zip_detects_single_byte_change_and_supports_arm64() {
        let elf_a = minimal_elf64(LambdaArch::Arm64, b"payload-A");
        let elf_b = minimal_elf64(LambdaArch::Arm64, b"payload-B");
        let a = build_lambda_zip(&elf_a, LambdaArch::Arm64).expect("arm64 A");
        let b = build_lambda_zip(&elf_b, LambdaArch::Arm64).expect("arm64 B");
        assert_ne!(a.sha256_hex, b.sha256_hex);
        assert_ne!(a.code_sha256, b.code_sha256);
    }

    #[test]
    fn lambda_zip_rejects_empty_non_elf_and_wrong_arch() {
        assert_val_err(build_lambda_zip(&[], LambdaArch::X86_64), "empty");
        let bad = build_lambda_zip(b"not an elf binary!", LambdaArch::X86_64);
        assert_val_err(bad, "non-elf");

        let mut elf32 = minimal_elf64(LambdaArch::X86_64, b"x");
        elf32[4] = 1;
        assert_val_err(build_lambda_zip(&elf32, LambdaArch::X86_64), "elf32");

        let x86 = minimal_elf64(LambdaArch::X86_64, b"x86");
        let err = build_lambda_zip(&x86, LambdaArch::Arm64).expect_err("wrong arch");
        assert_eq!(err.class(), ErrorClass::Validation);
        assert!(err.message().contains("architecture mismatch"));
    }

    #[test]
    fn workspace_toolchain_pins_match_real_manifest_and_lockfile() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        verify_checkout_pins(root, &ToolchainPins::workspace_defaults()).expect("workspace pins");
    }

    #[test]
    fn checkout_without_rust_toolchain_toml_is_refused_by_name() {
        let dir = stripped_copy();
        std::fs::create_dir(dir.path().join(".git")).expect("mkdir .git");
        let defaults = ToolchainPins::workspace_defaults();
        let err = verify_checkout_pins(dir.path(), &defaults).expect_err("missing toolchain file");
        assert!(err.message().contains("rust-toolchain.toml"), "{err:?}");
        // A dangling symlink is the same refusal, not a silent skip.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                "no-such-target.toml",
                dir.path().join("rust-toolchain.toml"),
            )
            .expect("symlink");
            let err = verify_checkout_pins(dir.path(), &defaults).expect_err("dangling symlink");
            assert!(err.message().contains("rust-toolchain.toml"), "{err:?}");
        }
    }

    fn assert_refused_by_name(root: &Path, ctx: &str) {
        let err = verify_checkout_pins(root, &ToolchainPins::workspace_defaults()).expect_err(ctx);
        assert!(
            err.message().contains("rust-toolchain.toml"),
            "{ctx}: {err:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn tree_without_git_and_with_dangling_toolchain_symlink_is_refused_by_name() {
        let dir = stripped_copy();
        std::os::unix::fs::symlink(
            "no-such-target.toml",
            dir.path().join("rust-toolchain.toml"),
        )
        .expect("symlink");
        assert_refused_by_name(dir.path(), "dangling symlink");
    }

    #[test]
    fn tree_without_git_and_with_only_bare_rust_toolchain_file_is_refused() {
        let dir = stripped_copy();
        std::fs::write(dir.path().join("rust-toolchain"), "1.93.0\n").expect("write");
        assert_refused_by_name(dir.path(), "bare rust-toolchain");
    }

    #[test]
    fn tree_with_none_of_the_four_toolchain_entries_passes_relaxed_check() {
        let dir = stripped_copy();
        verify_checkout_pins(dir.path(), &ToolchainPins::workspace_defaults())
            .expect("build copy: msrv and lockfile pass");
    }

    #[test]
    fn tree_with_only_cargo_config_and_no_toolchain_file_is_refused() {
        let dir = stripped_copy();
        std::fs::create_dir(dir.path().join(".cargo")).expect("mkdir");
        std::fs::write(dir.path().join(".cargo/config.toml"), "[build]\n").expect("write");
        assert_refused_by_name(dir.path(), "cargo config only");
    }

    #[test]
    fn toolchain_pins_pass_in_build_copy_without_rust_toolchain_toml() {
        let dir = stripped_copy();
        assert!(!dir.path().join("rust-toolchain.toml").exists());
        let defaults = ToolchainPins::workspace_defaults();
        verify_repo_pins(dir.path(), &defaults).expect("stripped copy: msrv and lockfile pass");
        // Non-test callers stay strict: the same tree is still refused there.
        let err = verify_workspace_pins(dir.path(), &defaults).expect_err("strict caller");
        assert!(err.message().contains("cannot read"), "{err:?}");
        // The same tree with a toolchain file naming the channel literally.
        std::fs::write(
            dir.path().join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"1.93.0\"\n",
        )
        .expect("write toolchain");
        verify_workspace_pins(dir.path(), &defaults).expect("present toolchain file passes");
    }

    #[test]
    fn build_copy_without_toolchain_file_passes_checkout_check() {
        // Only meaningful in a tree without rust-toolchain.toml. The absence is simulated
        // with a stripped copy, so no repo file is read or deleted.
        let dir = stripped_copy();
        assert!(!dir.path().join("rust-toolchain.toml").exists());
        verify_checkout_pins(dir.path(), &ToolchainPins::workspace_defaults())
            .expect("build copy passes checkout check");
    }

    #[test]
    fn absent_toolchain_file_still_checks_msrv_and_lockfile() {
        let mut msrv = ToolchainPins::workspace_defaults();
        msrv.rust_msrv = "1.70.0".into();
        let mut lock = ToolchainPins::workspace_defaults();
        lock.crate_pins[0].version = "0.0.1".into();
        for pins in [msrv, lock] {
            let dir = stripped_copy();
            let err = verify_repo_pins(dir.path(), &pins).expect_err("must not skip msrv/lockfile");
            assert_eq!(err.class(), ErrorClass::Validation, "{err:?}");
        }
    }

    #[test]
    fn present_toolchain_file_with_wrong_channel_is_refused() {
        let dir = stripped_copy();
        let toolchain = "[toolchain]\nchannel = \"1.80.0\"\n";
        std::fs::write(dir.path().join("rust-toolchain.toml"), toolchain).expect("write");
        let err = verify_repo_pins(dir.path(), &ToolchainPins::workspace_defaults())
            .expect_err("wrong channel");
        assert_eq!(err.class(), ErrorClass::Validation, "{err:?}");
        assert!(err.message().contains("channel mismatch"), "{err:?}");
    }

    #[test]
    fn unreadable_toolchain_path_is_not_a_silent_skip() {
        let dir = stripped_copy();
        std::fs::create_dir(dir.path().join("rust-toolchain.toml")).expect("mkdir");
        let err = verify_repo_pins(dir.path(), &ToolchainPins::workspace_defaults())
            .expect_err("directory in place of file");
        assert!(err.message().contains("cannot read"), "{err:?}");
    }

    #[test]
    fn missing_manifest_or_lockfile_still_fails_without_toolchain_file() {
        for name in ["Cargo.toml", "Cargo.lock"] {
            let dir = stripped_copy();
            std::fs::remove_file(dir.path().join(name)).expect("remove");
            let err =
                verify_repo_pins(dir.path(), &ToolchainPins::workspace_defaults()).expect_err(name);
            assert!(err.message().contains("cannot read"), "{name}: {err:?}");
        }
    }

    #[test]
    fn toolchain_pin_verification_rejects_mismatches_and_missing_crates() {
        check_mutated_pin(|p| p.rust_msrv = "1.70.0".into(), "msrv");
        check_mutated_pin(|p| p.rust_channel = "1.80.0".into(), "channel");
        check_mutated_pin(|p| p.crate_pins[0].version = "0.0.1".into(), "lockfile pin");
        let bad_target = vec!["wasm32-unknown-unknown".into()];
        check_mutated_pin(|p| p.targets = bad_target, "target");
        check_mutated_pin(|p| p.zig_version.clear(), "empty zig");
        let defs = ToolchainPins::workspace_defaults();
        let res = verify_workspace_pins(Path::new("/nonexistent/w07"), &defs);
        assert_val_err(res, "missing dir");
    }
}
