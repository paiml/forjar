//! `execute_import` run with a stand-in provider: what it stores, what it refuses, and which
//! folder it removes.

use super::provider::ImportProvider;
use super::provider_exec::{execute_import, folder_id, remove_staging, ExecutionContext};
use super::provider_exec_move::atomic_move_to_store_with;
use super::tests_provider_exec::sample_config;
#[cfg(unix)]
use std::path::PathBuf;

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
#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn atomic_move_to_store_cross_device_copies_renames_atomically_and_preserves_tree() {
    use std::os::unix::fs::PermissionsExt;

    let staging_root = tempfile::tempdir().unwrap();
    let store_root = tempfile::tempdir().unwrap();

    let staging = staging_root.path().join("forjar-staging-1");
    std::fs::create_dir_all(staging.join("bin")).unwrap();
    std::fs::create_dir_all(staging.join("empty_dir")).unwrap();
    std::fs::create_dir_all(staging.join("readonly_dir")).unwrap();
    std::fs::create_dir_all(staging.join("sticky_dir")).unwrap();

    let tool = staging.join("bin/tool");
    std::fs::write(&tool, b"#!/bin/sh\necho hi\n").unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o4755)).unwrap();

    let secret = staging.join("readonly_dir/secret.txt");
    std::fs::write(&secret, b"locked").unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o444)).unwrap();
    std::fs::set_permissions(
        staging.join("readonly_dir"),
        std::fs::Permissions::from_mode(0o555),
    )
    .unwrap();
    std::fs::set_permissions(
        staging.join("sticky_dir"),
        std::fs::Permissions::from_mode(0o1755),
    )
    .unwrap();

    std::os::unix::fs::symlink("tool", staging.join("bin/link")).unwrap();
    std::os::unix::fs::symlink("/nonexistent/target", staging.join("dangling")).unwrap();

    let other_staging = staging_root.path().join("forjar-staging-other");
    std::fs::create_dir_all(&other_staging).unwrap();
    std::fs::write(other_staging.join("keep.txt"), b"other").unwrap();

    let entry_dir = store_root.path().join("abc123");
    std::fs::create_dir_all(&entry_dir).unwrap();
    std::fs::write(entry_dir.join("keep.yaml"), b"sibling").unwrap();
    let target = entry_dir.join("content");

    let mut calls = 0usize;
    let mut final_src: Option<PathBuf> = None;
    atomic_move_to_store_with(&staging, &target, |src, dst| {
        calls += 1;
        if calls == 1 {
            assert_eq!(src, staging.as_path());
            assert_eq!(dst, target.as_path());
            Err(std::io::Error::from(std::io::ErrorKind::CrossesDevices))
        } else {
            assert_eq!(src.parent(), target.parent());
            assert_eq!(dst, target.as_path());
            final_src = Some(src.to_path_buf());
            std::fs::rename(src, dst)
        }
    })
    .unwrap();

    assert_eq!(calls, 2, "expected EXDEV then one atomic sibling rename");
    assert!(final_src.is_some());
    assert!(!staging.exists(), "original staging folder must be removed");
    assert!(other_staging.join("keep.txt").is_file());
    assert!(entry_dir.join("keep.yaml").is_file());

    let leftovers: Vec<_> = std::fs::read_dir(&entry_dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".forjar-move-"))
        .collect();
    assert!(leftovers.is_empty(), "temp dir leaked: {leftovers:?}");

    assert_eq!(
        std::fs::read(target.join("bin/tool")).unwrap(),
        b"#!/bin/sh\necho hi\n"
    );
    let tool_mode = std::fs::symlink_metadata(target.join("bin/tool"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(
        tool_mode & 0o7000,
        0,
        "setuid/setgid/sticky must be stripped"
    );
    assert_eq!(tool_mode & 0o777, 0o755);

    let sticky_mode = std::fs::symlink_metadata(target.join("sticky_dir"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(sticky_mode & 0o7000, 0, "dir sticky bit must be stripped");
    assert_eq!(sticky_mode & 0o777, 0o755);

    assert!(target.join("empty_dir").is_dir());
    assert_eq!(
        std::fs::read_link(target.join("bin/link")).unwrap(),
        PathBuf::from("tool")
    );
    assert_eq!(
        std::fs::read_link(target.join("dangling")).unwrap(),
        PathBuf::from("/nonexistent/target")
    );
    let ro_dir = target.join("readonly_dir");
    assert_eq!(
        std::fs::symlink_metadata(&ro_dir)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o555
    );
    assert_eq!(std::fs::read(ro_dir.join("secret.txt")).unwrap(), b"locked");
    std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn atomic_move_to_store_cross_device_cleans_up_temp_on_rename_failure() {
    let dir = tempfile::tempdir().unwrap();
    let staging = dir.path().join("staging");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(staging.join("file.txt"), b"data").unwrap();

    let entry_dir = dir.path().join("store/abc123");
    let target = entry_dir.join("content");

    let mut calls = 0usize;
    let err = atomic_move_to_store_with(&staging, &target, |_src, _dst| {
        calls += 1;
        if calls == 1 {
            Err(std::io::Error::from(std::io::ErrorKind::CrossesDevices))
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected failure",
            ))
        }
    })
    .unwrap_err();

    assert!(err.contains("atomic move"), "{err}");
    assert!(staging.join("file.txt").is_file(), "staging stays on error");
    assert!(!target.exists());
    let leftovers: Vec<_> = std::fs::read_dir(&entry_dir).unwrap().flatten().collect();
    assert!(leftovers.is_empty(), "temp dir leaked: {leftovers:?}");
}

#[test]
fn atomic_move_to_store_cross_device_cleans_up_temp_on_copy_failure() {
    let dir = tempfile::tempdir().unwrap();
    let missing_staging = dir.path().join("does-not-exist");
    let entry_dir = dir.path().join("store/abc123");
    let target = entry_dir.join("content");

    let err = atomic_move_to_store_with(&missing_staging, &target, |_src, _dst| {
        Err(std::io::Error::from(std::io::ErrorKind::CrossesDevices))
    })
    .unwrap_err();

    assert!(err.contains("cross-device copy"), "{err}");
    let leftovers: Vec<_> = std::fs::read_dir(&entry_dir).unwrap().flatten().collect();
    assert!(leftovers.is_empty(), "temp dir leaked: {leftovers:?}");
}

#[cfg(unix)]
#[test]
fn atomic_move_to_store_cross_device_rejects_symlink_staging() {
    let dir = tempfile::tempdir().unwrap();
    let real_dir = dir.path().join("real");
    std::fs::create_dir_all(&real_dir).unwrap();
    std::fs::write(real_dir.join("file.txt"), b"outside").unwrap();

    let staging_link = dir.path().join("staging-link");
    std::os::unix::fs::symlink(&real_dir, &staging_link).unwrap();

    let entry_dir = dir.path().join("store/abc123");
    let target = entry_dir.join("content");

    let err = atomic_move_to_store_with(&staging_link, &target, |_src, _dst| {
        Err(std::io::Error::from(std::io::ErrorKind::CrossesDevices))
    })
    .unwrap_err();
    assert!(err.contains("cross-device copy"), "{err}");

    let trailing_slash = PathBuf::from(format!("{}/", staging_link.display()));
    let err_slash = atomic_move_to_store_with(&trailing_slash, &target, |_src, _dst| {
        Err(std::io::Error::from(std::io::ErrorKind::CrossesDevices))
    })
    .unwrap_err();
    assert!(err_slash.contains("cross-device copy"), "{err_slash}");

    assert!(!target.exists(), "symlink staging must not create target");
    assert!(real_dir.join("file.txt").is_file());
    let leftovers: Vec<_> = std::fs::read_dir(&entry_dir).unwrap().flatten().collect();
    assert!(leftovers.is_empty(), "temp dir leaked: {leftovers:?}");
}

#[cfg(unix)]
#[test]
fn atomic_move_to_store_cross_device_cleans_up_readonly_subdir_on_rename_failure() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let staging = dir.path().join("staging");
    let ro = staging.join("readonly_sub");
    std::fs::create_dir_all(&ro).unwrap();
    std::fs::write(ro.join("secret.txt"), b"locked").unwrap();
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();

    let entry_dir = dir.path().join("store/abc123");
    let target = entry_dir.join("content");

    let mut calls = 0usize;
    let err = atomic_move_to_store_with(&staging, &target, |_src, _dst| {
        calls += 1;
        if calls == 1 {
            Err(std::io::Error::from(std::io::ErrorKind::CrossesDevices))
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected rename failure",
            ))
        }
    })
    .unwrap_err();

    assert!(err.contains("atomic move"), "{err}");
    assert!(!target.exists());
    let leftovers: Vec<_> = std::fs::read_dir(&entry_dir).unwrap().flatten().collect();
    assert!(
        leftovers.is_empty(),
        "read-only temp dir leaked: {leftovers:?}"
    );
    std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
}
