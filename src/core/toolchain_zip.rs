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
            rust_msrv: "1.91.0".into(),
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
    verify_lockfile_pins(cargo_toml, cargo_lock, &pins.crate_pins)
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
    let actual = toml_field(content, section, key)?;
    if actual != expected {
        return Err(val_err(format!(
            "[{section}].{key} mismatch: expected {expected}, found {actual}"
        )));
    }
    Ok(())
}

fn toml_field(content: &str, section: &str, key: &str) -> Result<String, ForjarError> {
    let doc: toml::Value =
        toml::from_str(content).map_err(|e| val_err(format!("invalid TOML: {e}")))?;
    doc.get(section)
        .and_then(|t| t.get(key))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| val_err(format!("missing [{section}].{key}")))
}

/// Check each pin against the versions the `cargo_toml` package itself depends on.
/// A copy that only another crate pulls in does not satisfy a pin.
fn verify_lockfile_pins(
    cargo_toml: &str,
    cargo_lock: &str,
    pins: &[CratePin],
) -> Result<(), ForjarError> {
    let package = toml_field(cargo_toml, "package", "name")?;
    let doc: toml::Value =
        toml::from_str(cargo_lock).map_err(|e| val_err(format!("invalid Cargo.lock: {e}")))?;
    let packages = doc
        .get("package")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| val_err("Cargo.lock missing [[package]] array"))?;
    // A workspace package has no `source`; a registry crate of the same name does.
    let mut roots = packages
        .iter()
        .filter(|p| str_field(p, "name") == Some(package.as_str()) && p.get("source").is_none());
    let root = roots
        .next()
        .ok_or_else(|| val_err(format!("Cargo.lock has no entry for package {package}")))?;
    if roots.next().is_some() {
        return Err(val_err(format!(
            "Cargo.lock has several entries for package {package}"
        )));
    }

    for pin in pins {
        let found = direct_versions(packages, root, &pin.name)?;
        if found.is_empty() {
            return Err(val_err(format!(
                "Cargo.lock: {package} does not depend on pinned crate {}=={}",
                pin.name, pin.version
            )));
        }
        if found.iter().any(|v| *v != pin.version) {
            return Err(val_err(format!(
                "Cargo.lock: {package} depends on {} {}, pinned {}",
                pin.name,
                found.join(" and "),
                pin.version
            )));
        }
    }
    Ok(())
}

fn str_field<'a>(pkg: &'a toml::Value, key: &str) -> Option<&'a str> {
    pkg.get(key).and_then(toml::Value::as_str)
}

/// Versions of `name` that the dependency list of `root` can mean. An entry is `name`,
/// `name version` or `name version (source)`. A bare `name` means every version the
/// lockfile holds; an entry that matches no package is an error.
fn direct_versions<'a>(
    packages: &'a [toml::Value],
    root: &toml::Value,
    name: &str,
) -> Result<Vec<&'a str>, ForjarError> {
    let deps = root.get("dependencies").and_then(toml::Value::as_array);
    let mut found = Vec::new();
    for dep in deps.into_iter().flatten().filter_map(toml::Value::as_str) {
        let mut words = dep.split_whitespace();
        if words.next() != Some(name) {
            continue;
        }
        let wanted = words.next();
        let before = found.len();
        found.extend(
            packages
                .iter()
                .filter(|p| str_field(p, "name") == Some(name))
                .filter_map(|p| str_field(p, "version"))
                .filter(|v| wanted.is_none_or(|w| w == *v)),
        );
        if found.len() == before {
            return Err(val_err(format!(
                "Cargo.lock has no package for dependency {dep}"
            )));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests_pins;

#[cfg(test)]
mod tests {
    use super::tests_pins::{stripped_copy, verify_checkout_pins};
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

    fn check_mutated_pin(mutate: impl FnOnce(&mut ToolchainPins), reason: &str) {
        let dir = stripped_copy();
        let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("rust-toolchain.toml");
        let toolchain = std::fs::read_to_string(real)
            .unwrap_or_else(|_| "[toolchain]\nchannel = \"1.93.0\"\n".into());
        std::fs::write(dir.path().join("rust-toolchain.toml"), toolchain).expect("write");
        let mut pins = ToolchainPins::workspace_defaults();
        mutate(&mut pins);
        let err = verify_workspace_pins(dir.path(), &pins).expect_err(reason);
        assert!(err.message().contains(reason), "{reason}: {err:?}");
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
    fn toolchain_pin_verification_rejects_mismatches_and_missing_crates() {
        check_mutated_pin(|p| p.rust_msrv = "1.70.0".into(), "rust-version");
        check_mutated_pin(|p| p.rust_channel = "1.80.0".into(), "channel");
        check_mutated_pin(|p| p.crate_pins[0].version = "0.0.1".into(), "pinned");
        let bad_target = vec!["wasm32-unknown-unknown".into()];
        check_mutated_pin(|p| p.targets = bad_target, "unsupported");
        check_mutated_pin(|p| p.zig_version.clear(), "non-empty");
        let defs = ToolchainPins::workspace_defaults();
        let res = verify_workspace_pins(Path::new("/nonexistent/w07"), &defs);
        assert_val_err(res, "missing dir");
    }
}
