//! Refs #990: `scripts/install-hooks.sh` must install real git hooks (such as
//! `pre-push`) into `.git/hooks/` and never install `*.sh` helper/test scripts.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn scripts_hooks_dir_contains_no_shell_scripts() {
    let hooks_dir = repo_root().join("scripts/hooks");
    let entries: Vec<String> = fs::read_dir(&hooks_dir)
        .expect("read scripts/hooks")
        .map(|e| {
            e.expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert!(
        entries.iter().any(|n| n == "pre-push"),
        "scripts/hooks must contain pre-push: {entries:?}"
    );
    let scripts: Vec<&String> = entries.iter().filter(|n| n.ends_with(".sh")).collect();
    assert!(
        scripts.is_empty(),
        "scripts/hooks must not contain *.sh test/helper scripts: {scripts:?}"
    );
}

#[test]
fn install_hooks_installs_pre_push_and_skips_sh_helpers() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let init = Command::new("git")
        .args(["init", "--quiet", "--template="])
        .current_dir(root)
        .status()
        .expect("git init");
    assert!(init.success(), "git init failed");

    let scripts_dir = root.join("scripts");
    let hooks_dir = scripts_dir.join("hooks");
    fs::create_dir_all(&hooks_dir).expect("mkdir scripts/hooks");

    let src_root = repo_root();
    fs::copy(
        src_root.join("scripts/install-hooks.sh"),
        scripts_dir.join("install-hooks.sh"),
    )
    .expect("copy install-hooks.sh");
    fs::copy(
        src_root.join("scripts/hooks/pre-push"),
        hooks_dir.join("pre-push"),
    )
    .expect("copy pre-push");
    fs::write(
        hooks_dir.join("decoy-test.sh"),
        "#!/usr/bin/env bash\nexit 0\n",
    )
    .expect("write decoy-test.sh");

    let out = Command::new("bash")
        .arg("scripts/install-hooks.sh")
        .current_dir(root)
        .output()
        .expect("run install-hooks.sh");
    assert!(
        out.status.success(),
        "install-hooks.sh failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let installed = root.join(".git/hooks/pre-push");
    assert!(installed.is_file(), "pre-push was not installed");
    let mode = fs::metadata(&installed)
        .expect("stat pre-push")
        .permissions()
        .mode();
    assert!(mode & 0o111 != 0, "installed pre-push is not executable");
    assert!(
        !Path::new(&root.join(".git/hooks/decoy-test.sh")).exists(),
        "install-hooks.sh must skip *.sh helper/test scripts"
    );
}

#[test]
fn test_pre_push_hook_script_passes() {
    let out = Command::new("bash")
        .arg(repo_root().join("scripts/test-pre-push-hook.sh"))
        .output()
        .expect("run scripts/test-pre-push-hook.sh");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "test-pre-push-hook.sh failed: stdout={stdout} stderr={stderr}"
    );
    assert!(
        stdout.contains("pre-push policy: all cases pass"),
        "unexpected stdout: {stdout}"
    );
}
