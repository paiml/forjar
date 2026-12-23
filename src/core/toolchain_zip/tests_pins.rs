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
    verify_lockfile_pins(&cargo_toml, &cargo_lock, &pins.crate_pins)?;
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
pub(super) fn stripped_copy() -> tempfile::TempDir {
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
    assert_refused_by_name(dir.path(), "missing toolchain file");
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
    verify_checkout_pins(stripped_copy().path(), &ToolchainPins::workspace_defaults())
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
fn tree_with_a_file_named_dot_cargo_is_refused_by_name() {
    let dir = stripped_copy();
    std::fs::write(dir.path().join(".cargo"), "x").expect("write");
    assert_refused_by_name(dir.path(), "regular file named .cargo");
}

#[test]
fn toolchain_pins_pass_in_build_copy_without_rust_toolchain_toml() {
    let dir = stripped_copy();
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
fn absent_toolchain_file_still_checks_msrv_and_lockfile() {
    type Mutate = fn(&mut ToolchainPins);
    let cases: [(Mutate, &str); 4] = [
        (|p| p.rust_msrv = "1.70.0".into(), "rust-version"),
        (|p| p.crate_pins[0].version = "0.0.1".into(), "pinned"),
        (
            |p| p.targets = vec!["wasm32-unknown-unknown".into()],
            "unsupported",
        ),
        (|p| p.zig_version.clear(), "non-empty"),
    ];
    for (mutate, want) in cases {
        let mut pins = ToolchainPins::workspace_defaults();
        mutate(&mut pins);
        let err = verify_checkout_pins(stripped_copy().path(), &pins).expect_err(want);
        assert_eq!(err.class(), ErrorClass::Validation, "{err:?}");
        assert!(err.message().contains(want), "{err:?}");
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

/// Lockfile check of `app`, whose dependency list is `deps`, against the pin `lib` 1.0.0.
fn check_lib_pin(deps: &str, others: &str) -> Result<(), ForjarError> {
    let lock = format!(
        "[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [{deps}]\n{others}"
    );
    let pin = CratePin {
        name: "lib".into(),
        version: "1.0.0".into(),
    };
    verify_lockfile_pins("[package]\nname = \"app\"\n", &lock, &[pin])
}

const LIB_1: &str = "[[package]]\nname = \"lib\"\nversion = \"1.0.0\"\n";
const LIB_2: &str = "[[package]]\nname = \"lib\"\nversion = \"2.0.0\"\n";

#[test]
fn pin_is_checked_against_the_direct_dependency() {
    let both = format!("{LIB_1}{LIB_2}");
    check_lib_pin("\"lib\"", LIB_1).expect("single version, bare entry");
    check_lib_pin("\"lib 1.0.0\"", &both).expect("direct 1.0.0, indirect 2.0.0");
    let source = "\"lib 1.0.0 (registry+https://example.com/index)\"";
    check_lib_pin(source, &both).expect("entry that also names its source");
}

#[test]
fn indirect_copy_of_the_pinned_version_does_not_hide_a_drifted_pin() {
    let both = format!("{LIB_1}{LIB_2}");
    for (deps, others, want) in [
        (
            "\"lib 2.0.0\"",
            both.as_str(),
            "app depends on lib 2.0.0, pinned 1.0.0",
        ),
        ("\"lib\"", LIB_2, "app depends on lib 2.0.0, pinned 1.0.0"),
        (
            "\"lib 1.0.0\", \"lib 2.0.0\"",
            both.as_str(),
            "app depends on lib 1.0.0 and 2.0.0, pinned 1.0.0",
        ),
        (
            "\"lib-extra\"",
            LIB_1,
            "app does not depend on pinned crate lib==1.0.0",
        ),
        ("", LIB_1, "app does not depend on pinned crate lib==1.0.0"),
    ] {
        let err = check_lib_pin(deps, others).expect_err(want);
        assert_eq!(err.class(), ErrorClass::Validation, "{err:?}");
        assert!(err.message().contains(want), "{deps}: {err:?}");
    }
}

#[test]
fn entries_that_do_not_name_one_package_are_refused() {
    let both = format!("{LIB_1}{LIB_2}");
    let second_app = format!("{LIB_1}[[package]]\nname = \"app\"\nversion = \"0.2.0\"\n");
    for (deps, others, want) in [
        (
            "\"lib 1.0.0\"",
            LIB_2,
            "no package for dependency lib 1.0.0",
        ),
        (
            "\"lib 1.0.0\", \"lib 2.0.0\"",
            LIB_1,
            "no package for dependency lib 2.0.0",
        ),
        ("\"lib\"", "", "no package for dependency lib"),
        (
            "\"lib\"",
            both.as_str(),
            "app depends on lib 1.0.0 and 2.0.0, pinned 1.0.0",
        ),
        (
            "\"lib\"",
            second_app.as_str(),
            "several entries for package app",
        ),
    ] {
        let err = check_lib_pin(deps, others).expect_err(want);
        assert_eq!(err.class(), ErrorClass::Validation, "{err:?}");
        assert!(err.message().contains(want), "{deps}: {err:?}");
    }
}

#[test]
fn registry_crate_with_the_package_name_is_not_the_package() {
    let lock = "[[package]]\nname = \"app\"\nversion = \"9.0.0\"\nsource = \"registry+x\"\n";
    let err = verify_lockfile_pins("[package]\nname = \"app\"\n", lock, &[]).expect_err("no app");
    assert!(
        err.message().contains("no entry for package app"),
        "{err:?}"
    );
}

#[test]
fn drifted_base64_in_the_real_lockfile_is_refused() {
    let dir = stripped_copy();
    let path = dir.path().join("Cargo.lock");
    let lock = std::fs::read_to_string(&path).expect("read");
    let (head, tail) = lock
        .split_once("\nname = \"forjar\"\n")
        .expect("forjar entry");
    let drifted = tail.replacen("\"base64 0.22.1\"", "\"base64 0.23.1\"", 1);
    assert_ne!(drifted, tail, "forjar lists base64 with its version");
    std::fs::write(&path, format!("{head}\nname = \"forjar\"\n{drifted}")).expect("write");
    let err = verify_checkout_pins(dir.path(), &ToolchainPins::workspace_defaults())
        .expect_err("drifted base64");
    assert!(
        err.message().contains("base64 0.23.1, pinned 0.22.1"),
        "{err:?}"
    );
}
