use super::*;
use std::os::unix::fs::{symlink, PermissionsExt};

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir(&root).unwrap();
    let file = dir.path().join("index.db");
    (dir, root, file)
}

fn build_at(root: &Path, file: &Path) -> Result<u64, ForjarError> {
    build(root, file, &|_| false)
}

fn assert_refused(root: &Path, file: &Path, why: &str) {
    let before = std::fs::read(file).ok();
    let err = build_at(root, file).unwrap_err().to_string();
    assert!(err.contains(why), "{err}");
    assert_eq!(std::fs::read(file).ok(), before);
}

#[test]
fn foreign_file_written_at_target_during_scan_is_not_overwritten() {
    let (_d, root, file) = setup();
    std::fs::write(root.join("x"), b"x").unwrap();
    let wrote = std::cell::Cell::new(false);
    let err = build(&root, &file, &|_| {
        if !wrote.replace(true) {
            std::fs::write(&file, b"foreign payload").unwrap();
        }
        false
    })
    .unwrap_err()
    .to_string();
    assert!(err.contains("is not a find index"), "{err}");
    assert_eq!(std::fs::read(&file).unwrap(), b"foreign payload");
    assert!(!sibling(&file, ".new").exists());
}

#[test]
fn sqlite_sibling_files_next_to_tmp_are_refused_and_never_deleted() {
    for ext in ["-journal", "-wal", "-shm"] {
        let (_d, root, file) = setup();
        let side = sibling(&sibling(&file, ".new"), ext);
        std::fs::write(&side, b"other program data").unwrap();
        assert_refused(&root, &file, "already exists");
        assert_eq!(std::fs::read(&side).unwrap(), b"other program data");
        assert!(!sibling(&file, ".new").exists());
    }
}

#[test]
fn unreadable_old_list_during_scan_is_not_replaced() {
    let (_d, root, file) = setup();
    std::fs::write(root.join("x"), b"x").unwrap();
    build_at(&root, &file).unwrap();
    // Keep `root` non-empty (add a second file) so only the unreadable old list can fail the build.
    std::fs::write(root.join("y"), b"y").unwrap();
    let locked = std::cell::Cell::new(false);
    let res = build(&root, &file, &|_| {
        if !locked.replace(true) {
            std::fs::set_permissions(&file, PermissionsExt::from_mode(0o000)).unwrap();
        }
        false
    });
    assert!(locked.get(), "skip callback must have locked the old list");
    let unreadable = File::open(&file).is_err();
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o600)).unwrap();
    if unreadable {
        assert!(res.is_err(), "unreadable old list must fail closed");
        let conn = Connection::open(&file).unwrap();
        let entries: i64 = conn
            .query_row("SELECT entries FROM snapshot", [], |r| r.get(0))
            .unwrap();
        assert_eq!(entries, 1, "original 1-entry snapshot must survive intact");
    }
}

#[test]
fn readable_find_index_without_snapshot_table_fails_closed_on_empty_scan() {
    let (_d, root, file) = setup();
    let conn = Connection::open(&file).unwrap();
    conn.execute_batch(&format!(
        "PRAGMA application_id = {APP_ID}; PRAGMA user_version = 0; CREATE TABLE dummy (x);"
    ))
    .unwrap();
    drop(conn);
    assert_refused(&root, &file, "holds nothing");
}

#[test]
fn replaced_tmp_file_is_detected_before_rename_and_left_alone() {
    let (_d, root, file) = setup();
    std::fs::write(root.join("x"), b"x").unwrap();
    let tmp = sibling(&file, ".new");
    let swapped = std::cell::Cell::new(false);
    let err = build(&root, &file, &|p| {
        if p.ends_with("x") && !swapped.replace(true) {
            let other = file.with_file_name("other.tmp");
            std::fs::write(&other, b"someone else").unwrap();
            std::fs::rename(&other, &tmp).unwrap();
        }
        false
    })
    .unwrap_err()
    .to_string();
    assert!(err.contains("was replaced during the build"), "{err}");
    assert_eq!(std::fs::read(&tmp).unwrap(), b"someone else");
    assert!(!file.exists());
}

fn relative_to_cwd(target: &Path) -> PathBuf {
    let cwd = std::env::current_dir().unwrap();
    let depth = cwd.components().count().saturating_sub(1);
    let mut rel = PathBuf::new();
    for _ in 0..depth {
        rel.push("..");
    }
    rel.push(target.strip_prefix("/").unwrap());
    rel
}

#[test]
fn relative_root_is_stored_as_absolute_path() {
    let (_d, root, file) = setup();
    std::fs::write(root.join("a"), b"x").unwrap();
    let rel = relative_to_cwd(&root);
    assert!(!rel.is_absolute());
    build_at(&rel, &file).unwrap();
    let conn = Connection::open(&file).unwrap();
    let stored: Vec<u8> = conn
        .query_row("SELECT root FROM snapshot", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, bytes(&std::path::absolute(&rel).unwrap()));
}

#[test]
fn second_look_under_lock_refuses_newly_planted_target_and_wal() {
    let (_d, root, file) = setup();
    let err = hooks::with_hook(
        |point, f, _| {
            if point == hooks::Point::AfterLock {
                std::fs::write(f, b"raced target").unwrap();
            }
        },
        || build_at(&root, &file),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("is not a find index"), "{err}");
    assert_eq!(std::fs::read(&file).unwrap(), b"raced target");

    let (_d2, root2, file2) = setup();
    let wal = sibling(&sibling(&file2, ".new"), "-wal");
    let err2 = hooks::with_hook(
        |point, _, t| {
            if point == hooks::Point::AfterLock {
                std::fs::write(sibling(t, "-wal"), b"raced wal").unwrap();
            }
        },
        || build_at(&root2, &file2),
    )
    .unwrap_err()
    .to_string();
    assert!(err2.contains("already exists"), "{err2}");
    assert_eq!(std::fs::read(&wal).unwrap(), b"raced wal");
}

#[test]
fn sync_runs_strictly_before_rename() {
    let (_d, root, file) = setup();
    let synced = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = std::rc::Rc::clone(&synced);
    hooks::with_hook(
        move |point, f, t| {
            if point == hooks::Point::AfterSync {
                assert!(t.exists(), "tmp must still exist when sync finishes");
                assert!(!f.exists(), "file must not exist before rename");
                seen.set(true);
            }
        },
        || build_at(&root, &file),
    )
    .unwrap();
    assert!(synced.get(), "sync_all must run before rename");
    assert!(file.exists());
    assert!(!sibling(&file, ".new").exists());
}

#[test]
fn create_new_refuses_raced_tmp_file_and_preserves_it() {
    let (_d, root, file) = setup();
    let tmp = sibling(&file, ".new");
    File::create(&tmp).unwrap();
    let err = hooks::with_hook(
        |point, _, t| {
            if point == hooks::Point::BeforeCreateNew {
                std::fs::write(t, b"raced tmp").unwrap();
            }
        },
        || build_at(&root, &file),
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("File exists") || err.contains("exists"),
        "{err}"
    );
    assert_eq!(std::fs::read(&tmp).unwrap(), b"raced tmp");
    assert!(!file.exists());
}

#[test]
fn foreign_wal_db_swapped_onto_target_during_scan_is_refused_without_creating_shm() {
    for via_symlink in [false, true] {
        let (d, root, file) = setup();
        std::fs::write(root.join("x"), b"x").unwrap();
        let wal_db = d.path().join("foreign_wal.db");
        let conn = Connection::open(&wal_db).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; CREATE TABLE t (x); INSERT INTO t VALUES (1);",
        )
        .unwrap();
        drop(conn);
        let swapped = std::cell::Cell::new(false);
        let err = build(&root, &file, &|_| {
            if !swapped.replace(true) {
                if via_symlink {
                    symlink(&wal_db, &file).unwrap();
                } else {
                    std::fs::rename(&wal_db, &file).unwrap();
                }
            }
            false
        })
        .unwrap_err()
        .to_string();
        assert!(err.contains("is not a find index"), "{via_symlink}: {err}");
        assert!(
            !sibling(&file, "-shm").exists(),
            "SQLite must never open foreign WAL DB and create -shm"
        );
        if via_symlink {
            assert!(
                !sibling(&wal_db, "-shm").exists(),
                "SQLite must never follow symlink to foreign WAL DB and create -shm"
            );
        }
    }
}

#[test]
fn rejected_commit_does_not_promote_tmp_to_finished_app_id() {
    let (_d, root, file) = setup();
    std::fs::write(root.join("x"), b"x").unwrap();
    build_at(&root, &file).unwrap();
    std::fs::remove_file(root.join("x")).unwrap();

    let tmp = sibling(&file, ".new");
    let tmp_file = create_new(&tmp).unwrap();
    let meta = tmp_file.metadata().unwrap();
    let staged = Staged {
        path: &tmp,
        file: &tmp_file,
        id: (meta.dev(), meta.ino()),
    };
    let filled = fill(&staged, &root, &|_| false).unwrap();
    assert!(is_unfinished_index(&tmp).unwrap());
    assert!(!is_index(&tmp).unwrap());
    assert!(commit_staged(&staged, &root, &file, filled).is_err());
    assert!(is_unfinished_index(&tmp).unwrap());
    assert!(!is_index(&tmp).unwrap());
}
