//! `execute_import` run with a stand-in provider: what it stores, what it refuses, and which
//! folder it removes.

use super::provider::ImportProvider;
use super::provider_exec::{
    execute_import, folder_id, move_with, remove_staging, ExecutionContext,
};
use super::tests_provider_exec::sample_config;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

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

/// A rename that refuses to leave the folder `dir`, as between two file systems.
fn rename_within(dir: &Path) -> impl Fn(&Path, &Path) -> std::io::Result<()> + '_ {
    move |from, to| {
        if from.starts_with(dir) && to.starts_with(dir) {
            return std::fs::rename(from, to);
        }
        Err(std::io::ErrorKind::CrossesDevices.into())
    }
}

/// `staging` with a program, a link and a folder without write permission; the entry to fill.
fn two_file_systems(root: &Path) -> (PathBuf, PathBuf) {
    let staging = root.join("staging");
    let entry = root.join("store/abc");
    std::fs::create_dir_all(staging.join("bin")).unwrap();
    std::fs::create_dir_all(&entry).unwrap();
    std::fs::write(staging.join("bin/tool"), "x").unwrap();
    std::os::unix::fs::symlink("bin/tool", staging.join("link")).unwrap();
    for (path, mode) in [("bin/tool", 0o755), ("bin", 0o555)] {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(staging.join(path), mode).unwrap();
    }
    (staging, entry)
}

fn names(dir: &Path) -> Vec<String> {
    let names = std::fs::read_dir(dir).unwrap();
    names
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn a_move_between_file_systems_keeps_modes_and_links() {
    let dir = tempfile::tempdir().unwrap();
    let (staging, entry) = two_file_systems(dir.path());
    std::fs::write(dir.path().join("other"), "not ours").unwrap();

    move_with(&staging, &entry.join("content"), rename_within(&entry)).unwrap();

    let mode = |p: &str| entry.join(p).metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(mode("content/bin/tool"), 0o755);
    assert_eq!(mode("content/bin"), 0o555);
    let link = std::fs::read_link(entry.join("content/link")).unwrap();
    assert_eq!(link, Path::new("bin/tool"));
    assert_eq!(names(&entry), ["content"], "nothing half done stays");
    assert!(!staging.exists());
    assert!(dir.path().join("other").exists());
    remove_staging(&entry, folder_id(&entry));
}

#[test]
fn a_move_that_fails_half_way_leaves_no_entry_and_the_staging_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (staging, entry) = two_file_systems(dir.path());
    let target = entry.join("content");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("there"), "already").unwrap();

    move_with(&staging, &target, rename_within(&entry)).unwrap_err();

    assert_eq!(names(&entry), ["content"]);
    assert_eq!(names(&target), ["there"]);
    assert!(staging.join("bin/tool").exists());
    remove_staging(&staging, folder_id(&staging));
}

#[test]
fn a_failed_move_removes_the_folder_of_the_entry_that_it_made() {
    let dir = tempfile::tempdir().unwrap();
    let (staging, entry) = two_file_systems(dir.path());
    let new = entry.with_file_name("new");
    let refuse = |_: &Path, _: &Path| Err(std::io::ErrorKind::CrossesDevices.into());

    move_with(&staging, &new.join("content"), refuse).unwrap_err();
    move_with(&staging, &entry.join("content"), refuse).unwrap_err();

    assert!(!new.exists());
    assert!(names(&entry).is_empty(), "it was there before, so it stays");
    assert!(staging.join("bin/tool").exists());
    remove_staging(&staging, folder_id(&staging));
}

#[test]
fn a_refused_rename_on_one_file_system_is_not_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (staging, entry) = two_file_systems(dir.path());
    let refuse = |_: &Path, _: &Path| Err(std::io::ErrorKind::PermissionDenied.into());

    let err = move_with(&staging, &entry.join("content"), refuse).unwrap_err();

    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(names(&entry).is_empty());
    remove_staging(&staging, folder_id(&staging));
}
