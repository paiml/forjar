//! Tests for `hash_staging_dir` fidelity (modes, empty directories, dangling
//! symlinks) and concurrent equal imports (`place_in_store`, `execute_import`,
//! `write_meta`).

use super::meta::{new_meta, read_meta, write_meta};
use super::provider::ImportProvider;
#[cfg(unix)]
use super::provider_exec::dir_stats;
use super::provider_exec::{
    create_staging, execute_import, folder_id, hash_staging_dir, place_in_store, remove_staging,
    ExecutionContext,
};
#[cfg(unix)]
use super::provider_exec_move::atomic_move_to_store_with;
use super::tests_provider_exec::sample_config;
use std::sync::{Arc, Barrier};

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

#[cfg(unix)]
#[test]
fn file_mode_change_produces_different_hash_and_store_entry() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let d1 = root.path().join("s1");
    let d2 = root.path().join("s2");
    std::fs::create_dir_all(&d1).unwrap();
    std::fs::create_dir_all(&d2).unwrap();

    let f1 = d1.join("tool");
    let f2 = d2.join("tool");
    std::fs::write(&f1, b"#!/bin/sh\necho ok\n").unwrap();
    std::fs::write(&f2, b"#!/bin/sh\necho ok\n").unwrap();
    std::fs::set_permissions(&f1, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::set_permissions(&f2, std::fs::Permissions::from_mode(0o755)).unwrap();

    let h1 = hash_staging_dir(&d1).unwrap();
    let h2 = hash_staging_dir(&d2).unwrap();
    assert_ne!(h1, h2, "mode 0o644 and 0o755 must produce distinct hashes");

    let store = root.path().join("store");
    let c1 = store
        .join(h1.strip_prefix("blake3:").unwrap())
        .join("content");
    let c2 = store
        .join(h2.strip_prefix("blake3:").unwrap())
        .join("content");
    place_in_store(&d1, &c1, &h1).unwrap();
    place_in_store(&d2, &c2, &h2).unwrap();
    assert_ne!(c1, c2);
    assert!(c1.join("tool").is_file());
    assert!(c2.join("tool").is_file());
}

#[test]
fn empty_subdirectory_changes_hash_and_hashes_alone() {
    let root = tempfile::tempdir().unwrap();
    let without = root.path().join("without");
    let with_empty = root.path().join("with_empty");
    let only_empty = root.path().join("only_empty");

    std::fs::create_dir_all(&without).unwrap();
    std::fs::write(without.join("a.txt"), b"hello").unwrap();

    std::fs::create_dir_all(with_empty.join("empty_sub")).unwrap();
    std::fs::write(with_empty.join("a.txt"), b"hello").unwrap();

    std::fs::create_dir_all(only_empty.join("empty_sub")).unwrap();

    let h_without = hash_staging_dir(&without).unwrap();
    let h_with = hash_staging_dir(&with_empty).unwrap();
    let h_only = hash_staging_dir(&only_empty).unwrap();

    assert_ne!(
        h_without, h_with,
        "adding an empty subdirectory must change the hash"
    );
    assert!(h_only.starts_with("blake3:"));
}

#[cfg(unix)]
#[test]
fn dangling_symlink_changes_hash_and_differs_from_regular_file() {
    let root = tempfile::tempdir().unwrap();
    let link_a = root.path().join("link_a");
    let link_b = root.path().join("link_b");
    let reg_file = root.path().join("reg_file");

    std::fs::create_dir_all(&link_a).unwrap();
    std::fs::create_dir_all(&link_b).unwrap();
    std::fs::create_dir_all(&reg_file).unwrap();

    std::os::unix::fs::symlink("/nonexistent/one", link_a.join("ptr")).unwrap();
    std::os::unix::fs::symlink("/nonexistent/two", link_b.join("ptr")).unwrap();
    std::fs::write(reg_file.join("ptr"), b"/nonexistent/one").unwrap();

    let h_a = hash_staging_dir(&link_a).unwrap();
    let h_b = hash_staging_dir(&link_b).unwrap();
    let h_reg = hash_staging_dir(&reg_file).unwrap();

    assert!(h_a.starts_with("blake3:"));
    assert_ne!(
        h_a, h_b,
        "different symlink targets must produce distinct hashes"
    );
    assert_ne!(
        h_a, h_reg,
        "symlink must not collide with regular file holding target bytes"
    );
    assert_eq!(dir_stats(&link_a), (0, 0));
}

#[test]
fn concurrent_equal_place_in_store_both_succeed() {
    let root = tempfile::tempdir().unwrap();
    let s1 = root.path().join("staging-1");
    let s2 = root.path().join("staging-2");
    std::fs::create_dir_all(&s1).unwrap();
    std::fs::create_dir_all(&s2).unwrap();
    std::fs::write(s1.join("bin.txt"), b"identical").unwrap();
    std::fs::write(s2.join("bin.txt"), b"identical").unwrap();

    let hash = hash_staging_dir(&s1).unwrap();
    assert_eq!(hash, hash_staging_dir(&s2).unwrap());

    let content_dir = root.path().join("store/entry/content");
    let barrier = Arc::new(Barrier::new(2));

    let run_one = |staging: std::path::PathBuf| {
        let b = Arc::clone(&barrier);
        let target = content_dir.clone();
        let h = hash.clone();
        std::thread::spawn(move || {
            let made = folder_id(&staging);
            b.wait();
            let res = place_in_store(&staging, &target, &h);
            remove_staging(&staging, made);
            res
        })
    };

    let t1 = run_one(s1.clone());
    let t2 = run_one(s2.clone());
    t1.join().unwrap().unwrap();
    t2.join().unwrap().unwrap();

    assert_eq!(
        std::fs::read(content_dir.join("bin.txt")).unwrap(),
        b"identical"
    );
    assert!(!s1.exists());
    assert!(!s2.exists());
}

#[test]
fn concurrent_equal_execute_import_both_succeed_without_leftovers() {
    let root = tempfile::tempdir().unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let root_path = root.path().to_path_buf();

    let spawn_import = || {
        let b = Arc::clone(&barrier);
        let rp = root_path.clone();
        std::thread::spawn(move || {
            let ctx = stand_in(&rp);
            let config = sample_config(ImportProvider::Cargo, "ripgrep");
            b.wait();
            execute_import(&config, &ctx)
        })
    };

    let h1 = spawn_import();
    let h2 = spawn_import();
    let r1 = h1.join().unwrap().unwrap();
    let r2 = h2.join().unwrap().unwrap();

    assert_eq!(r1.store_hash, r2.store_hash);
    assert_eq!(r1.store_path, r2.store_path);

    let entry = std::path::Path::new(&r1.store_path);
    let meta = read_meta(entry).unwrap();
    assert_eq!(meta.store_hash, r1.store_hash);

    let staging_left = std::fs::read_dir(root.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("staging"))
        .count();
    assert_eq!(staging_left, 0);

    let tmp_left = std::fs::read_dir(entry)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
        .count();
    assert_eq!(tmp_left, 0);
}

#[test]
fn concurrent_write_meta_both_succeed_without_tmp_leftovers() {
    let root = tempfile::tempdir().unwrap();
    let entry = root.path().join("entry");
    let barrier = Arc::new(Barrier::new(2));

    let spawn_writer = || {
        let b = Arc::clone(&barrier);
        let dir = entry.clone();
        std::thread::spawn(move || {
            let meta = new_meta("blake3:abc", "import:cargo", &[], "x86_64", "cargo");
            b.wait();
            write_meta(&dir, &meta)
        })
    };

    let h1 = spawn_writer();
    let h2 = spawn_writer();
    h1.join().unwrap().unwrap();
    h2.join().unwrap().unwrap();

    let loaded = read_meta(&entry).unwrap();
    assert_eq!(loaded.store_hash, "blake3:abc");

    let tmp_left = std::fs::read_dir(&entry)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
        .count();
    assert_eq!(tmp_left, 0);
}

#[test]
fn tampered_existing_content_dir_still_fails_closed() {
    let root = tempfile::tempdir().unwrap();
    let staging = root.path().join("staging");
    let content_dir = root.path().join("store/entry/content");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::create_dir_all(&content_dir).unwrap();
    std::fs::write(staging.join("f.txt"), b"expected").unwrap();
    std::fs::write(content_dir.join("f.txt"), b"tampered").unwrap();

    let expected_hash = hash_staging_dir(&staging).unwrap();
    let err = place_in_store(&staging, &content_dir, &expected_hash)
        .unwrap_err()
        .into_message();
    assert!(err.contains("does not match its address"), "{err}");
    assert_eq!(
        std::fs::read(content_dir.join("f.txt")).unwrap(),
        b"tampered"
    );
}

#[cfg(unix)]
#[test]
fn cross_device_exdev_preserves_staging_hash_fidelity() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let staging = root.path().join("staging");
    let empty_priv = staging.join("priv_empty");
    std::fs::create_dir_all(&empty_priv).unwrap();
    std::fs::set_permissions(&empty_priv, std::fs::Permissions::from_mode(0o700)).unwrap();

    let exec_file = staging.join("run.sh");
    std::fs::write(&exec_file, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&exec_file, std::fs::Permissions::from_mode(0o755)).unwrap();

    let data_file = staging.join("data.txt");
    std::fs::write(&data_file, b"payload").unwrap();
    std::fs::set_permissions(&data_file, std::fs::Permissions::from_mode(0o644)).unwrap();

    std::os::unix::fs::symlink("/nonexistent/dangling", staging.join("link")).unwrap();

    let expected = hash_staging_dir(&staging).unwrap();
    let target = root.path().join("store/entry/content");
    let mut calls = 0usize;
    atomic_move_to_store_with(&staging, &target, |src, dst| {
        calls += 1;
        if calls == 1 {
            Err(std::io::Error::from(std::io::ErrorKind::CrossesDevices))
        } else {
            std::fs::rename(src, dst)
        }
    })
    .unwrap();

    assert_eq!(calls, 2);
    assert_eq!(hash_staging_dir(&target).unwrap(), expected);
}

#[cfg(unix)]
#[test]
fn special_mode_bits_on_regular_file_are_rejected() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let staging = root.path().join("staging");
    std::fs::create_dir_all(&staging).unwrap();
    let suid = staging.join("suid");
    std::fs::write(&suid, b"bin").unwrap();
    std::fs::set_permissions(&suid, std::fs::Permissions::from_mode(0o4755)).unwrap();

    let err = hash_staging_dir(&staging).unwrap_err();
    assert!(err.contains("special mode bits"), "{err}");
}

#[cfg(unix)]
#[test]
fn symlink_at_content_dir_is_rejected_by_place_in_store() {
    let root = tempfile::tempdir().unwrap();
    let staging = root.path().join("staging");
    let decoy = root.path().join("decoy");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::create_dir_all(&decoy).unwrap();
    std::fs::write(staging.join("f.txt"), b"same").unwrap();
    std::fs::write(decoy.join("f.txt"), b"same").unwrap();
    let hash = hash_staging_dir(&staging).unwrap();

    let live_target = root.path().join("store/live/content");
    std::fs::create_dir_all(live_target.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&decoy, &live_target).unwrap();
    let err_live = place_in_store(&staging, &live_target, &hash)
        .unwrap_err()
        .into_message();
    assert!(
        err_live.contains("does not match its address"),
        "{err_live}"
    );

    let dangling_target = root.path().join("store/dangling/content");
    std::fs::create_dir_all(dangling_target.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink("/nonexistent/store-target", &dangling_target).unwrap();
    let err_dangling = place_in_store(&staging, &dangling_target, &hash)
        .unwrap_err()
        .into_message();
    assert!(
        err_dangling.contains("does not match its address"),
        "{err_dangling}"
    );
}

#[test]
fn create_staging_normalizes_trailing_slash() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().join("forjar-staging");
    let with_slash = std::path::PathBuf::from(format!("{}/", base.display()));
    let created = create_staging(&with_slash).unwrap();
    assert!(created.is_dir());
    assert_eq!(created.parent(), Some(root.path()));
    assert!(created
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("forjar-staging-"));
    std::fs::remove_dir_all(&created).unwrap();
}

#[cfg(unix)]
#[test]
fn dir_mode_change_produces_different_hash() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let d1 = root.path().join("d1");
    let d2 = root.path().join("d2");
    std::fs::create_dir_all(d1.join("sub")).unwrap();
    std::fs::create_dir_all(d2.join("sub")).unwrap();
    std::fs::set_permissions(d1.join("sub"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(d2.join("sub"), std::fs::Permissions::from_mode(0o700)).unwrap();

    assert_ne!(
        hash_staging_dir(&d1).unwrap(),
        hash_staging_dir(&d2).unwrap()
    );
}

#[cfg(unix)]
#[test]
fn self_referential_symlink_cycle_hashes_without_recursing() {
    let root = tempfile::tempdir().unwrap();
    let staging = root.path().join("staging");
    std::fs::create_dir_all(&staging).unwrap();
    std::os::unix::fs::symlink(".", staging.join("self_loop")).unwrap();

    let hash = hash_staging_dir(&staging).unwrap();
    assert!(hash.starts_with("blake3:"));
}

#[test]
fn differently_named_empty_subdirs_produce_different_hashes() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("a");
    let b = root.path().join("b");
    std::fs::create_dir_all(a.join("empty_a")).unwrap();
    std::fs::create_dir_all(b.join("empty_b")).unwrap();

    assert_ne!(hash_staging_dir(&a).unwrap(), hash_staging_dir(&b).unwrap());
}
