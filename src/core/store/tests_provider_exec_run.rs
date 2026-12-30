//! `execute_import` run with a stand-in provider: what it stores, what it refuses, and which
//! folder it removes.

use super::provider::ImportProvider;
use super::provider_exec::{execute_import, folder_id, remove_staging, ExecutionContext};
use super::tests_provider_exec::sample_config;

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

/// Find two writable parent directories on different filesystems, if the host has them.
fn two_different_filesystems() -> Option<(tempfile::TempDir, tempfile::TempDir)> {
    use std::os::unix::fs::MetadataExt;
    let roots: Vec<_> = [
        std::path::PathBuf::from("/dev/shm"),
        std::env::temp_dir(),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"),
    ]
    .into_iter()
    .filter_map(|p| std::fs::metadata(&p).ok().map(|m| (p, m.dev())))
    .collect();
    let (first_path, first_dev) = roots.first()?;
    let (other_path, _) = roots.iter().find(|(_, dev)| dev != first_dev)?;
    Some((
        tempfile::tempdir_in(first_path).ok()?,
        tempfile::tempdir_in(other_path).ok()?,
    ))
}

#[test]
fn execute_import_succeeds_across_different_filesystems() {
    let Some((staging_fs, store_fs)) = two_different_filesystems() else {
        return;
    };
    let mut ctx = stand_in(store_fs.path());
    ctx.staging_dir = staging_fs.path().join("staging");

    // Place a sibling in the staging parent to verify nothing else is removed.
    let sibling = staging_fs.path().join("sibling-keep");
    std::fs::write(&sibling, b"untouched").unwrap();

    let config = sample_config(ImportProvider::Cargo, "ripgrep");
    let got = execute_import(&config, &ctx).unwrap();

    assert_eq!(got.file_count, 1);
    let entry = ctx
        .store_dir
        .join(got.store_hash.strip_prefix("blake3:").unwrap());
    assert_eq!(
        std::fs::read_to_string(entry.join("content/bin/ripgrep")).unwrap(),
        "1.0 ripgrep\n"
    );
    assert!(entry.join("meta.yaml").is_file());
    assert_eq!(staging_left(&staging_fs), 0);
    assert!(
        sibling.is_file(),
        "sibling file in staging parent must stay"
    );
}
