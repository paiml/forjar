//! Tests for FJ-1359: Provider execution bridge.

use super::provider::{
    all_providers, import_command, validate_import, ImportConfig, ImportProvider,
};
use super::provider_exec::{
    build_staging_script, execute_import, folder_id, hash_staging_dir, remove_staging,
    ExecutionContext,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn sample_config(provider: ImportProvider, reference: &str) -> ImportConfig {
    ImportConfig {
        provider,
        reference: reference.to_string(),
        version: Some("1.0".to_string()),
        arch: "x86_64".to_string(),
        options: BTreeMap::new(),
    }
}

#[test]
fn all_providers_generate_valid_commands() {
    let refs = [
        (ImportProvider::Apt, "curl"),
        (ImportProvider::Cargo, "ripgrep"),
        (ImportProvider::Uv, "requests"),
        (ImportProvider::Nix, "nixpkgs#ripgrep"),
        (ImportProvider::Docker, "alpine"),
        (ImportProvider::Tofu, "./infra"),
        (ImportProvider::Terraform, "./infra"),
        (ImportProvider::Apr, "mistral-7b"),
    ];

    for (provider, reference) in refs {
        let config = sample_config(provider, reference);
        let cmd = import_command(&config);
        assert!(!cmd.is_empty(), "{provider:?} produced empty command");
        assert!(
            !cmd.contains('\0'),
            "{provider:?} command contains null byte"
        );
    }
}

#[test]
fn validate_import_rejects_empty_reference() {
    let config = ImportConfig {
        provider: ImportProvider::Apt,
        reference: String::new(),
        version: None,
        arch: "x86_64".to_string(),
        options: BTreeMap::new(),
    };
    let errors = validate_import(&config);
    assert!(!errors.is_empty());
    assert!(errors[0].contains("reference"));
}

#[test]
fn validate_import_rejects_empty_arch() {
    let config = ImportConfig {
        provider: ImportProvider::Cargo,
        reference: "ripgrep".to_string(),
        version: None,
        arch: String::new(),
        options: BTreeMap::new(),
    };
    let errors = validate_import(&config);
    assert!(errors.iter().any(|e| e.contains("arch")));
}

#[test]
fn build_staging_script_sets_staging_env() {
    let staging = PathBuf::from("/tmp/forjar-staging/test123");
    let script = build_staging_script("apt-get install -y curl", &staging);
    assert!(script.contains("export STAGING='/tmp/forjar-staging/test123'"));
    assert!(script.contains("mkdir -p \"$STAGING\""));
    assert!(script.contains("apt-get install -y curl"));
}

#[test]
fn hash_staging_dir_with_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("file1.txt"), b"hello").unwrap();
    std::fs::write(dir.path().join("file2.txt"), b"world").unwrap();

    let hash = hash_staging_dir(dir.path()).unwrap();
    assert!(hash.starts_with("blake3:"));
    assert_eq!(hash.len(), 64 + 7); // blake3: prefix + 64 hex chars
}

#[test]
fn hash_staging_dir_deterministic() {
    let dir1 = tempfile::tempdir().unwrap();
    std::fs::write(dir1.path().join("a.txt"), b"content").unwrap();
    std::fs::write(dir1.path().join("b.txt"), b"other").unwrap();

    let dir2 = tempfile::tempdir().unwrap();
    std::fs::write(dir2.path().join("a.txt"), b"content").unwrap();
    std::fs::write(dir2.path().join("b.txt"), b"other").unwrap();

    let hash1 = hash_staging_dir(dir1.path()).unwrap();
    let hash2 = hash_staging_dir(dir2.path()).unwrap();
    assert_eq!(
        hash1, hash2,
        "identical content must produce identical hash"
    );
}

#[test]
fn hash_staging_dir_empty_is_error() {
    let dir = tempfile::tempdir().unwrap();
    let result = hash_staging_dir(dir.path());
    assert!(result.is_err());
    assert!(result.unwrap_err().contains("empty"));
}

#[test]
fn hash_staging_dir_with_subdirectories() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("nested.txt"), b"nested content").unwrap();
    std::fs::write(dir.path().join("root.txt"), b"root content").unwrap();

    let hash = hash_staging_dir(dir.path()).unwrap();
    assert!(hash.starts_with("blake3:"));
}

#[test]
fn hash_staging_dir_different_content_different_hash() {
    let dir1 = tempfile::tempdir().unwrap();
    std::fs::write(dir1.path().join("f.txt"), b"version1").unwrap();

    let dir2 = tempfile::tempdir().unwrap();
    std::fs::write(dir2.path().join("f.txt"), b"version2").unwrap();

    let hash1 = hash_staging_dir(dir1.path()).unwrap();
    let hash2 = hash_staging_dir(dir2.path()).unwrap();
    assert_ne!(
        hash1, hash2,
        "different content must produce different hash"
    );
}

#[test]
fn execution_context_fields() {
    let ctx = ExecutionContext {
        store_dir: PathBuf::from("/var/lib/forjar/store"),
        staging_dir: PathBuf::from("/tmp/forjar-staging"),
        machine: crate::core::types::Machine {
            hostname: "test".to_string(),
            addr: "127.0.0.1".to_string(),
            user: "root".to_string(),
            arch: "x86_64".to_string(),
            ssh_key: None,
            roles: Vec::new(),
            transport: None,
            container: None,
            pepita: None,
            cost: 0,
            allowed_operators: vec![],
        },
        timeout_secs: Some(300),
    };
    assert_eq!(ctx.store_dir.display().to_string(), "/var/lib/forjar/store");
    assert_eq!(ctx.timeout_secs, Some(300));
}

/// A machine whose container runtime is the stand-in in `tests/fixtures/fake-runtime`: scripts run
/// here, but `cargo` is a fake that writes one file. Nothing is installed.
fn stand_in(root: &std::path::Path) -> ExecutionContext {
    let runtime = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/fake-runtime/docker"
    );
    let machine = serde_yaml_ng::from_str(&format!(
        "hostname: t\naddr: container\ntransport: container\ncontainer:\n  runtime: {runtime}\n  name: t\n"
    ))
    .unwrap();
    ExecutionContext {
        store_dir: root.join("store"),
        staging_dir: root.join("staging"),
        machine,
        timeout_secs: Some(60),
    }
}

/// How many staging folders of `stand_in` are left in `dir`.
fn staging_left(dir: &tempfile::TempDir) -> usize {
    let names = std::fs::read_dir(dir.path()).unwrap();
    names
        .filter(|e| {
            let name = e.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with("staging")
        })
        .count()
}

#[test]
fn execute_import_stores_what_the_provider_installed() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = stand_in(dir.path());
    let config = sample_config(ImportProvider::Cargo, "ripgrep");

    let got = execute_import(&config, &ctx).unwrap();

    assert_eq!(got.origin_ref, "cargo:ripgrep@1.0");
    assert_eq!(got.file_count, 1);
    let entry = ctx
        .store_dir
        .join(got.store_hash.strip_prefix("blake3:").unwrap());
    assert_eq!(got.store_path, entry.display().to_string());
    let installed = std::fs::read_to_string(entry.join("content/bin/ripgrep")).unwrap();
    assert_eq!(installed, "1.0 ripgrep\n");
    assert!(entry.join("meta.yaml").is_file());
    assert_eq!(staging_left(&dir), 0);
}

#[test]
fn execute_import_of_a_failed_provider_stores_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = stand_in(dir.path());
    let config = sample_config(ImportProvider::Cargo, "broken");

    let err = execute_import(&config, &ctx).unwrap_err();

    assert_eq!(err, "provider import returned exit code 7: no such crate");
    assert_eq!(staging_left(&dir), 0);
    assert!(!ctx.store_dir.exists());
}

#[test]
fn the_same_import_twice_succeeds_and_keeps_the_first_entry() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = stand_in(dir.path());
    let config = sample_config(ImportProvider::Cargo, "ripgrep");

    let first = execute_import(&config, &ctx).unwrap();
    let meta = std::path::Path::new(&first.store_path).join("meta.yaml");
    std::fs::write(&meta, "written by the first import").unwrap();
    let second = execute_import(&config, &ctx).unwrap();

    assert_eq!(second.store_path, first.store_path);
    assert_eq!(second.file_count, 1);
    assert_eq!(
        std::fs::read_to_string(&meta).unwrap(),
        "written by the first import"
    );
    assert_eq!(staging_left(&dir), 0);
}

#[test]
fn an_entry_with_other_content_is_refused_and_staging_is_emptied() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = stand_in(dir.path());
    let config = sample_config(ImportProvider::Cargo, "ripgrep");

    let first = execute_import(&config, &ctx).unwrap();
    let installed = std::path::Path::new(&first.store_path).join("content/bin/ripgrep");
    std::fs::write(&installed, "changed").unwrap();
    let err = execute_import(&config, &ctx).unwrap_err();

    assert!(err.contains("does not match its address"), "{err}");
    assert_eq!(std::fs::read_to_string(&installed).unwrap(), "changed");
    assert_eq!(staging_left(&dir), 0);
}

#[test]
fn an_import_that_failed_leaves_nothing_for_the_next_one() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = stand_in(dir.path());

    let locked = execute_import(&sample_config(ImportProvider::Cargo, "locked"), &ctx);
    assert!(locked.unwrap_err().contains("exit code 8"));
    assert_eq!(staging_left(&dir), 0);
    let empty = execute_import(&sample_config(ImportProvider::Cargo, "empty"), &ctx);
    assert!(empty.unwrap_err().contains("staging directory is empty"));
    assert_eq!(staging_left(&dir), 0);
}

#[test]
fn an_import_never_uses_or_removes_a_staging_folder_it_did_not_make() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = stand_in(dir.path());
    std::fs::create_dir(&ctx.staging_dir).unwrap();
    std::fs::write(ctx.staging_dir.join("of-another-import"), "x").unwrap();

    let got = execute_import(&sample_config(ImportProvider::Cargo, "ripgrep"), &ctx).unwrap();

    assert_eq!(got.file_count, 1);
    assert!(ctx.staging_dir.join("of-another-import").is_file());
    assert_eq!(staging_left(&dir), 1);
}

#[test]
fn cleaning_up_never_follows_a_link_out_of_the_staging_folder() {
    use std::os::unix::fs::PermissionsExt;
    for (name, left) in [("link-inside", 0), ("link-instead", 1)] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = stand_in(dir.path());
        let outside = dir.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("file"), "x").unwrap();
        std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o555)).unwrap();

        let got = execute_import(&sample_config(ImportProvider::Cargo, name), &ctx);

        assert!(got.unwrap_err().contains("exit code 8"), "{name}");
        assert_eq!(staging_left(&dir), left, "{name}");
        assert!(outside.join("file").is_file(), "{name}");
        let mode = outside.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o555, "{name}");
        std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// After the move to the store the name of the staging folder is free. A folder, or a link, that
/// somebody else puts there keeps its content and its mode.
#[test]
fn only_the_very_folder_the_import_made_is_removed() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (staging, moved) = (dir.path().join("staging"), dir.path().join("moved"));
    std::fs::create_dir(&staging).unwrap();
    let made = folder_id(&staging);
    std::fs::rename(&staging, &moved).unwrap();
    std::fs::create_dir(&staging).unwrap();
    std::fs::write(staging.join("theirs"), "x").unwrap();
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o555)).unwrap();

    remove_staging(&staging, made);

    let mode = staging.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o555);
    assert!(staging.join("theirs").is_file());
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::remove_dir_all(&staging).unwrap();
    std::os::unix::fs::symlink(&moved, &staging).unwrap();
    remove_staging(&staging, made);
    assert!(staging.is_symlink() && moved.is_dir());
    remove_staging(&moved, made);
    assert!(!moved.exists());
}

#[test]
fn all_eight_providers_covered() {
    let providers = all_providers();
    assert_eq!(providers.len(), 8);
}

#[test]
fn import_command_includes_version_for_apt() {
    let config = sample_config(ImportProvider::Apt, "curl");
    let cmd = import_command(&config);
    assert!(cmd.contains("=1.0"), "apt command should include =version");
}

#[test]
fn import_command_includes_version_for_cargo() {
    let config = sample_config(ImportProvider::Cargo, "ripgrep");
    let cmd = import_command(&config);
    assert!(
        cmd.contains("--version 1.0"),
        "cargo command should include --version"
    );
}

#[test]
fn import_command_includes_version_for_uv() {
    let config = sample_config(ImportProvider::Uv, "requests");
    let cmd = import_command(&config);
    assert!(
        cmd.contains("requests==1.0"),
        "uv command should include ==version"
    );
}

#[test]
fn staging_script_is_valid_shell() {
    let staging = PathBuf::from("/tmp/staging");
    let script = build_staging_script("echo hello", &staging);
    // Should be parseable as valid shell
    assert!(script.starts_with("export STAGING="));
    assert!(script.lines().count() >= 3);
}

#[test]
fn validate_nix_reference_format() {
    let config = ImportConfig {
        provider: ImportProvider::Nix,
        reference: "invalid".to_string(),
        version: None,
        arch: "x86_64".to_string(),
        options: BTreeMap::new(),
    };
    let errors = validate_import(&config);
    assert!(
        errors.iter().any(|e| e.contains("flake format")),
        "nix without # should warn"
    );
}

#[test]
fn validate_docker_no_spaces() {
    let config = ImportConfig {
        provider: ImportProvider::Docker,
        reference: "has space".to_string(),
        version: None,
        arch: "x86_64".to_string(),
        options: BTreeMap::new(),
    };
    let errors = validate_import(&config);
    assert!(errors.iter().any(|e| e.contains("spaces")));
}

#[test]
fn hash_staging_preserves_filename_in_hash() {
    // Different filenames with same content should produce different hashes
    let dir1 = tempfile::tempdir().unwrap();
    std::fs::write(dir1.path().join("alpha.txt"), b"same").unwrap();

    let dir2 = tempfile::tempdir().unwrap();
    std::fs::write(dir2.path().join("beta.txt"), b"same").unwrap();

    let hash1 = hash_staging_dir(dir1.path()).unwrap();
    let hash2 = hash_staging_dir(dir2.path()).unwrap();
    assert_ne!(
        hash1, hash2,
        "different filenames should produce different hashes"
    );
}

// ===== provider_exec helper function tests =====

use super::provider_exec::{atomic_move_to_store, dir_stats, walkdir};

#[test]
fn atomic_move_to_store_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let staging = dir.path().join("staging");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(staging.join("file.txt"), b"test").unwrap();

    let target = dir.path().join("store/abc123/content");
    atomic_move_to_store(&staging, &target).unwrap();

    assert!(target.join("file.txt").exists());
    assert!(!staging.exists());
}

#[test]
fn atomic_move_to_store_creates_parent_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let staging = dir.path().join("staging");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(staging.join("data.bin"), b"data").unwrap();

    let target = dir.path().join("deep/nested/store/content");
    atomic_move_to_store(&staging, &target).unwrap();

    assert!(target.join("data.bin").exists());
}

#[test]
fn dir_stats_counts_files_and_bytes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), b"hello").unwrap();
    std::fs::write(dir.path().join("b.txt"), b"world!").unwrap();

    let (count, size) = dir_stats(dir.path());
    assert_eq!(count, 2);
    assert_eq!(size, 11); // 5 + 6
}

#[test]
fn dir_stats_recursive() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("nested.txt"), b"nested").unwrap();
    std::fs::write(dir.path().join("root.txt"), b"root").unwrap();

    let (count, _size) = dir_stats(dir.path());
    assert_eq!(count, 2);
}

#[test]
fn dir_stats_empty_dir() {
    let dir = tempfile::tempdir().unwrap();
    let (count, size) = dir_stats(dir.path());
    assert_eq!(count, 0);
    assert_eq!(size, 0);
}

#[test]
fn walkdir_returns_files_with_sizes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), b"alpha").unwrap();
    let sub = dir.path().join("inner");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("b.txt"), b"beta").unwrap();

    let results = walkdir(dir.path()).unwrap();
    assert_eq!(results.len(), 2);
    let total_size: u64 = results.iter().map(|(_, s)| *s).sum();
    assert_eq!(total_size, 9); // 5 + 4
}

#[test]
fn walkdir_empty_dir() {
    let dir = tempfile::tempdir().unwrap();
    let results = walkdir(dir.path()).unwrap();
    assert!(results.is_empty());
}

#[test]
fn walkdir_nonexistent_dir_errors() {
    let result = walkdir(std::path::Path::new("/nonexistent_walkdir_test"));
    assert!(result.is_err());
}

#[test]
fn build_staging_script_preserves_command() {
    let script = build_staging_script(
        "apt-get install -y nginx=1.24.0",
        &PathBuf::from("/tmp/staging-test"),
    );
    assert!(script.contains("nginx=1.24.0"));
    assert!(script.contains("STAGING"));
}

#[test]
fn hash_staging_with_deeply_nested_structure() {
    let dir = tempfile::tempdir().unwrap();
    let deep = dir.path().join("a/b/c/d");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("leaf.txt"), b"leaf node").unwrap();

    let hash = hash_staging_dir(dir.path()).unwrap();
    assert!(hash.starts_with("blake3:"));
}
