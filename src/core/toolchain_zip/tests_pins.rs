use super::*;
use crate::core::error::ErrorClass;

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
        Ok(toolchain) => verify_toml_field(&toolchain, "toolchain", "channel", &pins.rust_channel),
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
pub(super) fn verify_checkout_pins(root: &Path, pins: &ToolchainPins) -> Result<(), ForjarError> {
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
