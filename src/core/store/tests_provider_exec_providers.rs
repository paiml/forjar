//! Stand-in provider tests for `execute_import`: verifies that every provider
//! (`apt`, `nix`, `tofu`, `terraform`, `apr`, `cargo`, `uv`, `docker`) stages
//! its artifacts into `$STAGING` and lands the expected files in the store.

#![cfg(unix)]

use super::meta::read_meta;
use super::provider::{ImportConfig, ImportProvider};
use super::provider_exec::{execute_import, ExecutionContext};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn write_exec(path: &Path, body: &str) {
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Build an `ExecutionContext` whose container runtime runs the import script
/// in bash with `bin_dir` prepended to `PATH`.
fn fake_ctx(root: &Path, bin_dir: &Path) -> ExecutionContext {
    let runtime = root.join("fake-runtime");
    write_exec(
        &runtime,
        &format!(
            "#!/bin/sh\n[ \"$1 $2 $4\" = \"exec -i bash\" ] || exit 64\nexport PATH=\"{}:$PATH\"\nexec bash\n",
            bin_dir.display()
        ),
    );
    let machine = serde_yaml_ng::from_str(&format!(
        "hostname: t\naddr: container\ntransport: container\ncontainer:\n  runtime: {}\n  name: t\n",
        runtime.display()
    ))
    .unwrap();
    ExecutionContext {
        store_dir: root.join("store"),
        staging_dir: root.join("staging"),
        machine,
        timeout_secs: Some(60),
    }
}

fn config_for(provider: ImportProvider, reference: &str, version: Option<&str>) -> ImportConfig {
    ImportConfig {
        provider,
        reference: reference.to_string(),
        version: version.map(str::to_string),
        arch: "x86_64".to_string(),
        options: BTreeMap::new(),
    }
}

fn entry_content(store_path: &str) -> PathBuf {
    Path::new(store_path).join("content")
}

#[test]
fn apt_stand_in_stores_downloaded_deb_and_cleans_lock_partial() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_exec(
        &bin.join("apt-get"),
        "#!/bin/sh\n\
         conf=\"\"\n\
         while [ $# -gt 0 ]; do\n\
           if [ \"$1\" = \"-c\" ]; then conf=\"$2\"; shift 2; continue; fi\n\
           pkg=\"$1\"; shift\n\
         done\n\
         dest=$(sed -n 's/^Dir::Cache::archives \"\\(.*\\)\";$/\\1/p' \"$conf\")\n\
         [ -n \"$dest\" ] || exit 9\n\
         : > \"$dest/lock\"\n\
         mkdir -p \"$dest/partial\"\n\
         : > \"$dest/partial/.apt-acquire-privs-test\"\n\
         printf 'deb:%s\\n' \"$pkg\" > \"$dest/nginx_1.24.0_amd64.deb\"\n",
    );

    let ctx = fake_ctx(root.path(), &bin);
    let got = execute_import(
        &config_for(ImportProvider::Apt, "nginx", Some("1.24.0")),
        &ctx,
    )
    .unwrap();

    let content = entry_content(&got.store_path);
    assert_eq!(
        std::fs::read_to_string(content.join("nginx_1.24.0_amd64.deb")).unwrap(),
        "deb:nginx=1.24.0\n"
    );
    assert!(!content.join("lock").exists());
    assert!(!content.join("partial").exists());
    let apt_conf_left = std::fs::read_dir(root.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".apt.conf"))
        .count();
    assert_eq!(apt_conf_left, 0);
    assert_eq!(
        read_meta(Path::new(&got.store_path)).unwrap().provider,
        "apt"
    );
}

#[test]
fn apt_failure_cleans_up_apt_conf_and_stores_nothing() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_exec(
        &bin.join("apt-get"),
        "#!/bin/sh\necho 'E: Unable to locate package' >&2\nexit 100\n",
    );

    let ctx = fake_ctx(root.path(), &bin);
    let err = execute_import(&config_for(ImportProvider::Apt, "missing", None), &ctx).unwrap_err();
    assert!(err.contains("exit code"), "{err}");
    assert!(!ctx.store_dir.exists());
    let apt_conf_left = std::fs::read_dir(root.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".apt.conf"))
        .count();
    assert_eq!(apt_conf_left, 0);
}

#[test]
fn apt_noop_download_fails_with_empty_staging() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_exec(
        &bin.join("apt-get"),
        "#!/bin/sh\n\
         conf=\"\"\n\
         while [ $# -gt 0 ]; do\n\
           if [ \"$1\" = \"-c\" ]; then conf=\"$2\"; shift 2; continue; fi\n\
           shift\n\
         done\n\
         dest=$(sed -n 's/^Dir::Cache::archives \"\\(.*\\)\";$/\\1/p' \"$conf\")\n\
         : > \"$dest/lock\"\n\
         mkdir -p \"$dest/partial\"\n",
    );

    let ctx = fake_ctx(root.path(), &bin);
    let err = execute_import(&config_for(ImportProvider::Apt, "nginx", None), &ctx).unwrap_err();
    assert!(err.contains("staging directory is empty"), "{err}");
    assert!(!ctx.store_dir.exists());
}

#[test]
fn nix_stand_in_copies_out_path_into_staging() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    let nix_out = root.path().join("nix-store-out");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(nix_out.join("bin")).unwrap();
    std::fs::write(nix_out.join("bin/rg"), "nix-ripgrep\n").unwrap();

    write_exec(
        &bin.join("nix"),
        &format!("#!/bin/sh\nprintf '%s\\n' '{}'\n", nix_out.display()),
    );

    let ctx = fake_ctx(root.path(), &bin);
    let got = execute_import(
        &config_for(ImportProvider::Nix, "nixpkgs#ripgrep", None),
        &ctx,
    )
    .unwrap();

    let rg = entry_content(&got.store_path).join("bin/rg");
    assert_eq!(std::fs::read_to_string(&rg).unwrap(), "nix-ripgrep\n");
    assert_eq!(
        read_meta(Path::new(&got.store_path)).unwrap().provider,
        "nix"
    );
}

#[test]
fn nix_stand_in_handles_multiple_readonly_outputs() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    let out1 = root.path().join("nix-out");
    let out2 = root.path().join("nix-dev");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(out1.join("bin")).unwrap();
    std::fs::create_dir_all(out2.join("bin")).unwrap();
    std::fs::write(out1.join("bin/tool"), "exe\n").unwrap();
    std::fs::write(out2.join("bin/tool-config"), "cfg\n").unwrap();
    std::fs::set_permissions(out1.join("bin"), std::fs::Permissions::from_mode(0o555)).unwrap();
    std::fs::set_permissions(out2.join("bin"), std::fs::Permissions::from_mode(0o555)).unwrap();
    std::fs::set_permissions(&out1, std::fs::Permissions::from_mode(0o555)).unwrap();
    std::fs::set_permissions(&out2, std::fs::Permissions::from_mode(0o555)).unwrap();

    write_exec(
        &bin.join("nix"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n%s' '{}' '{}'\n",
            out1.display(),
            out2.display()
        ),
    );

    let ctx = fake_ctx(root.path(), &bin);
    let got = execute_import(&config_for(ImportProvider::Nix, "nixpkgs#tool", None), &ctx).unwrap();

    let content = entry_content(&got.store_path);
    assert_eq!(
        std::fs::read_to_string(content.join("bin/tool")).unwrap(),
        "exe\n"
    );
    assert_eq!(
        std::fs::read_to_string(content.join("bin/tool-config")).unwrap(),
        "cfg\n"
    );
    std::fs::set_permissions(&out1, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&out2, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(out1.join("bin"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(out2.join("bin"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn nix_build_failure_is_not_swallowed_by_pipe() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_exec(
        &bin.join("nix"),
        "#!/bin/sh\necho 'flake error' >&2\nexit 12\n",
    );

    let ctx = fake_ctx(root.path(), &bin);
    let err = execute_import(
        &config_for(ImportProvider::Nix, "nixpkgs#broken", None),
        &ctx,
    )
    .unwrap_err();
    assert!(err.contains("exit code 12"), "{err}");
    assert!(!ctx.store_dir.exists());
}

#[test]
fn tofu_stand_in_stores_outputs_json() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_exec(
        &bin.join("tofu"),
        "#!/bin/sh\nprintf '{\"vpc_id\":{\"value\":\"vpc-123\"}}\\n'\n",
    );

    let ctx = fake_ctx(root.path(), &bin);
    let got = execute_import(&config_for(ImportProvider::Tofu, "./infra", None), &ctx).unwrap();

    let out = entry_content(&got.store_path).join("outputs.json");
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        "{\"vpc_id\":{\"value\":\"vpc-123\"}}\n"
    );
    assert_eq!(
        read_meta(Path::new(&got.store_path)).unwrap().provider,
        "tofu"
    );
}

#[test]
fn terraform_stand_in_stores_outputs_json() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_exec(
        &bin.join("terraform"),
        "#!/bin/sh\nprintf '{\"bucket\":{\"value\":\"bkt-456\"}}\\n'\n",
    );

    let ctx = fake_ctx(root.path(), &bin);
    let got = execute_import(
        &config_for(ImportProvider::Terraform, "./infra", None),
        &ctx,
    )
    .unwrap();

    let out = entry_content(&got.store_path).join("outputs.json");
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        "{\"bucket\":{\"value\":\"bkt-456\"}}\n"
    );
    assert_eq!(
        read_meta(Path::new(&got.store_path)).unwrap().provider,
        "terraform"
    );
}

#[test]
fn tofu_and_terraform_failures_store_nothing() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_exec(
        &bin.join("tofu"),
        "#!/bin/sh\necho 'no state' >&2\nexit 3\n",
    );
    write_exec(
        &bin.join("terraform"),
        "#!/bin/sh\necho 'no state' >&2\nexit 4\n",
    );

    let ctx = fake_ctx(root.path(), &bin);
    let err_tofu =
        execute_import(&config_for(ImportProvider::Tofu, "./infra", None), &ctx).unwrap_err();
    assert!(err_tofu.contains("exit code 3"), "{err_tofu}");
    let err_tf = execute_import(
        &config_for(ImportProvider::Terraform, "./infra", None),
        &ctx,
    )
    .unwrap_err();
    assert!(err_tf.contains("exit code 4"), "{err_tf}");
    assert!(!ctx.store_dir.exists());
}

#[test]
fn apr_stand_in_copies_pulled_symlinked_model_bytes_into_staging() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    let blobs = root.path().join("apr-blobs");
    let cache = root.path().join("apr-cache");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&blobs).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    let blob = blobs.join("sha256-blob");
    std::fs::write(&blob, "gguf-weights\n").unwrap();
    let model = cache.join("llama3.gguf");
    std::os::unix::fs::symlink(&blob, &model).unwrap();

    write_exec(
        &bin.join("apr"),
        &format!(
            "#!/bin/sh\nprintf 'Downloading model...\\n\\033[32mPath:\\033[0m %s  \\r\\n' '{}'\n",
            model.display()
        ),
    );

    let ctx = fake_ctx(root.path(), &bin);
    let got = execute_import(
        &config_for(ImportProvider::Apr, "meta-llama/Llama-3", None),
        &ctx,
    )
    .unwrap();

    let stored = entry_content(&got.store_path).join("llama3.gguf");
    assert!(
        std::fs::symlink_metadata(&stored)
            .unwrap()
            .file_type()
            .is_file(),
        "stored model must be a regular file, not an external symlink"
    );
    assert_eq!(std::fs::read_to_string(&stored).unwrap(), "gguf-weights\n");
    assert_eq!(
        read_meta(Path::new(&got.store_path)).unwrap().provider,
        "apr"
    );
}

#[test]
fn apr_missing_path_output_fails_cleanly() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_exec(&bin.join("apr"), "#!/bin/sh\necho 'no path printed'\n");

    let ctx = fake_ctx(root.path(), &bin);
    let err = execute_import(
        &config_for(ImportProvider::Apr, "meta-llama/Llama-3", None),
        &ctx,
    )
    .unwrap_err();
    assert!(err.contains("did not report a cached model path"), "{err}");
    assert!(!ctx.store_dir.exists());
}

#[test]
fn uv_and_cargo_stand_ins_store_artifacts() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_exec(
        &bin.join("uv"),
        "#!/bin/sh\nprintf 'flask-pkg\\n' > \"$STAGING/flask.py\"\n",
    );
    write_exec(
        &bin.join("cargo"),
        "#!/bin/sh\nmkdir -p \"$STAGING/bin\"\nprintf 'rg-bin\\n' > \"$STAGING/bin/rg\"\n",
    );

    let ctx = fake_ctx(root.path(), &bin);
    let uv_got =
        execute_import(&config_for(ImportProvider::Uv, "flask", Some("3.0")), &ctx).unwrap();
    assert_eq!(
        std::fs::read_to_string(entry_content(&uv_got.store_path).join("flask.py")).unwrap(),
        "flask-pkg\n"
    );

    let cargo_got = execute_import(
        &config_for(ImportProvider::Cargo, "ripgrep", Some("14.1.0")),
        &ctx,
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(entry_content(&cargo_got.store_path).join("bin/rg")).unwrap(),
        "rg-bin\n"
    );
}

#[test]
fn docker_stand_in_stores_exported_rootfs() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    let rootfs = root.path().join("fake-rootfs");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(rootfs.join("etc")).unwrap();
    std::fs::write(rootfs.join("etc/os-release"), "ID=alpine\n").unwrap();

    write_exec(
        &bin.join("docker"),
        &format!(
            "#!/bin/sh\n\
             case \"$1\" in\n\
               create) echo cid-1 ;;\n\
               export) tar -cf - -C '{}' . ;;\n\
               rm) echo \"$2\" ;;\n\
               *) exit 64 ;;\n\
             esac\n",
            rootfs.display()
        ),
    );

    let ctx = fake_ctx(root.path(), &bin);
    let got = execute_import(
        &config_for(ImportProvider::Docker, "alpine", Some("3.18")),
        &ctx,
    )
    .unwrap();

    let rel = entry_content(&got.store_path).join("etc/os-release");
    assert_eq!(std::fs::read_to_string(&rel).unwrap(), "ID=alpine\n");
    assert_eq!(
        read_meta(Path::new(&got.store_path)).unwrap().provider,
        "docker"
    );
}
