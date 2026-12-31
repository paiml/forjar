use super::*;
use std::ffi::OsStr;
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

fn number(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// The build fails with `why`, `file` keeps its bytes, and no half-built list stays.
fn assert_refused(root: &Path, file: &Path, why: &str) {
    let before = std::fs::read(file).ok();
    let err = build_at(root, file).unwrap_err().to_string();
    assert!(err.contains(why), "{err}");
    assert_eq!(std::fs::read(file).ok(), before);
}

#[test]
fn every_field_of_an_entry_is_stored_and_a_name_keeps_its_bytes() {
    let (_d, root, file) = setup();
    // macOS APFS rejects non-UTF-8 filenames; test raw non-UTF-8 bytes on non-macOS Unix.
    let name = if cfg!(target_os = "macos") {
        OsStr::new("d_utf8")
    } else {
        OsStr::from_bytes(b"d\xff")
    };
    let path = root.join(name);
    std::fs::write(&path, vec![7; 5000]).unwrap();
    std::fs::hard_link(&path, root.join("second")).unwrap();
    build_at(&root, &file).unwrap();
    let m = std::fs::metadata(&path).unwrap();
    let conn = Connection::open(&file).unwrap();
    let (kind, numbers) = conn
        .query_row("SELECT * FROM entry WHERE path = ?1", [bytes(&path)], |r| {
            let numbers: Vec<i64> = (2..9).map(|i| r.get(i).unwrap()).collect();
            Ok((r.get::<_, String>(1)?, numbers))
        })
        .unwrap();
    assert_eq!(kind, "file");
    let (disk, uid) = (m.blocks() as i64 * 512, i64::from(m.uid()));
    let (dev, ino) = (m.dev() as i64, m.ino() as i64);
    assert_eq!(numbers, [disk, 5000, m.mtime(), uid, 2, dev, ino]);
}

#[test]
fn the_snapshot_row_describes_the_build() {
    let (_d, root, file) = setup();
    std::fs::create_dir(root.join("one")).unwrap();
    std::fs::write(root.join("one/two"), b"x").unwrap();
    let before = now();
    assert_eq!(build_at(&root, &file).unwrap(), 2);
    let conn = Connection::open(&file).unwrap();
    assert_eq!(number(&conn, "SELECT count(*) FROM entry"), 2);
    assert_eq!(number(&conn, "SELECT count(*) FROM snapshot"), 1);
    assert_eq!(number(&conn, "SELECT entries FROM snapshot"), 2);
    let (shown, marked, started): (Vec<u8>, String, i64) = conn
        .query_row("SELECT root, mark, started FROM snapshot", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(shown, bytes(&root));
    assert_eq!(marked, mark(&root).unwrap());
    let fsid = nix::sys::statvfs::statvfs(&root).unwrap().filesystem_id();
    assert_eq!(marked.split(':').nth(1), Some(&*fsid.to_string()));
    assert!(before <= started && started <= now());
    assert_eq!(number(&conn, "PRAGMA user_version"), i64::from(LAYOUT));
}

#[test]
fn skipped_paths_are_not_stored() {
    let (_d, root, file) = setup();
    for name in ["kept", "left-out"] {
        std::fs::write(root.join(name), b"x").unwrap();
    }
    let built = build(&root, &file, &|p| p.ends_with("left-out")).unwrap();
    assert_eq!(built, 1);
}

#[test]
fn a_failed_build_leaves_the_old_list_and_no_new_file() {
    let (_d, root, file) = setup();
    build_at(&root, &file).unwrap();
    // A root that is a file: the walk fails after FILE.new was made.
    std::fs::remove_dir(&root).unwrap();
    std::fs::write(&root, b"not a folder").unwrap();
    assert_refused(&root, &file, "read ");
    assert!(!sibling(&file, ".new").exists());
}

#[test]
fn a_row_that_cannot_be_stored_fails_the_build() {
    let (_d, root, file) = setup();
    build_at(&root, &file).unwrap();
    let before = std::fs::read(&file).unwrap();
    std::fs::write(root.join("x"), b"x").unwrap();
    let new = sibling(&file, ".new");
    // The table goes away before the first row is stored.
    let break_table = |_: &Path| {
        let other = Connection::open(&new).unwrap();
        other.execute_batch("DROP TABLE IF EXISTS entry").unwrap();
        false
    };
    let err = build(&root, &file, &break_table).unwrap_err().to_string();
    assert!(err.contains("no such table"), "{err}");
    assert_eq!(std::fs::read(&file).unwrap(), before);
    assert!(!new.exists());
}

/// Looks at the files in the middle of a build: what a reader, a second build and a kill meet.
#[test]
fn a_running_build_keeps_the_old_list_whole_and_a_kill_leaves_a_file_the_next_build_takes() {
    let (d, root, file) = setup();
    build_at(&root, &file).unwrap();
    let old = std::fs::read(&file).unwrap();
    std::fs::write(root.join("x"), b"x").unwrap();
    let killed = d.path().join("killed");
    let look = |_: &Path| {
        let lock = File::open(sibling(&file, ".lock")).unwrap();
        assert!(matches!(lock.try_lock(), Err(TryLockError::WouldBlock)));
        let new = sibling(&file, ".new");
        assert_eq!(new.metadata().unwrap().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read(&file).unwrap(), old);
        std::fs::copy(&new, &killed).unwrap();
        false
    };
    build(&root, &file, &look).unwrap();
    std::fs::rename(&killed, sibling(&file, ".new")).unwrap();
    assert_eq!(build_at(&root, &file).unwrap(), 1);
}

#[test]
fn files_of_other_programs_are_refused_and_unchanged() {
    let (_d, root, file) = setup();
    std::fs::write(&file, b"not ours").unwrap();
    assert_refused(&root, &file, "is not a find index");
    std::fs::write(&file, b"").unwrap();
    assert_refused(&root, &file, "is not a find index");
    std::fs::remove_file(&file).unwrap();
    let conn = Connection::open(&file).unwrap();
    conn.execute_batch("CREATE TABLE t (x)").unwrap();
    drop(conn);
    assert_refused(&root, &file, "is not a find index");
    // Our id at the right place does not make another file format a list.
    let mut fake = vec![b'x'; 72];
    fake[68..].copy_from_slice(&APP_ID.to_be_bytes());
    std::fs::write(&file, fake).unwrap();
    assert_refused(&root, &file, "is not a find index");
}

#[test]
fn a_link_to_a_list_is_refused_and_stays_a_link() {
    let (d, root, file) = setup();
    let good = d.path().join("good.db");
    build_at(&root, &good).unwrap();
    symlink(&good, &file).unwrap();
    assert_refused(&root, &file, "is not a find index");
    assert!(file.symlink_metadata().unwrap().is_symlink());
}

#[test]
fn a_list_of_an_older_layout_is_replaced() {
    let (_d, root, file) = setup();
    build_at(&root, &file).unwrap();
    let conn = Connection::open(&file).unwrap();
    conn.execute_batch("PRAGMA user_version = 0; DROP TABLE entry")
        .unwrap();
    drop(conn);
    build_at(&root, &file).unwrap();
    let conn = Connection::open(&file).unwrap();
    assert_eq!(number(&conn, "SELECT count(*) FROM entry"), 0);
}

#[test]
fn a_list_may_sit_inside_the_folder_it_describes() {
    let (_d, root, _) = setup();
    let file = root.join("index.db");
    std::fs::write(root.join("x"), b"x").unwrap();
    build_at(&root, &file).unwrap();
    let built = build_at(&root, &file).unwrap();
    let conn = Connection::open(&file).unwrap();
    let mut rows = conn
        .prepare("SELECT path FROM entry ORDER BY path")
        .unwrap();
    let paths: Vec<Vec<u8>> = rows
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    // FILE.new is gone after the build, so it is not listed.
    let want = ["index.db", "index.db.lock", "x"].map(|n| bytes(&root.join(n)).to_vec());
    assert_eq!(paths, want);
    assert_eq!(built, 3);
}

#[test]
fn only_this_user_can_read_the_list_and_the_lock() {
    let (_d, root, file) = setup();
    build_at(&root, &file).unwrap();
    for f in [file.clone(), sibling(&file, ".lock")] {
        let mode = f.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{f:?}");
    }
}

#[test]
fn a_second_build_is_refused_while_the_lock_is_held() {
    let (_d, root, file) = setup();
    let held = File::create(sibling(&file, ".lock")).unwrap();
    held.try_lock().unwrap();
    assert_refused(&root, &file, "is held by another build");
    drop(held);
    build_at(&root, &file).unwrap();
}

#[test]
fn a_lock_that_is_a_link_or_holds_data_is_refused() {
    let (d, root, file) = setup();
    let (lock, target) = (sibling(&file, ".lock"), d.path().join("other"));
    std::fs::write(&target, b"").unwrap();
    symlink(&target, &lock).unwrap();
    assert_refused(&root, &file, "is not a lock file");
    std::fs::remove_file(&lock).unwrap();
    std::fs::write(&lock, b"data").unwrap();
    assert_refused(&root, &file, "is not a lock file");
    assert!(!sibling(&file, ".new").exists());
}

#[test]
fn a_leftover_new_file_is_replaced_only_when_it_is_empty_or_unfinished() {
    let (_d, root, file) = setup();
    let new = sibling(&file, ".new");
    File::create(&new).unwrap();
    build_at(&root, &file).unwrap();
    // A finished list named X.new must NOT be mistaken for a leftover and removed (#2589).
    std::fs::copy(&file, &new).unwrap();
    let finished = std::fs::read(&new).unwrap();
    assert_refused(&root, &file, "is not an unfinished find index");
    assert_eq!(std::fs::read(&new).unwrap(), finished);
    // An unfinished staging index (BUILDING_APP_ID) IS a leftover and may be taken over.
    let conn = Connection::open(&new).unwrap();
    conn.execute_batch(&format!("PRAGMA application_id = {BUILDING_APP_ID};"))
        .unwrap();
    drop(conn);
    build_at(&root, &file).unwrap();
    assert!(!new.exists());
    std::fs::write(&new, b"not ours").unwrap();
    assert_refused(&root, &file, "is not an unfinished find index");
    assert_eq!(std::fs::read(&new).unwrap(), b"not ours");
}

#[test]
fn a_refused_file_leaves_nothing_behind() {
    let (_d, root, file) = setup();
    std::fs::write(&file, b"not ours").unwrap();
    assert_refused(&root, &file, "is not a find index");
    assert!(!sibling(&file, ".lock").exists());
    std::fs::remove_file(&file).unwrap();
    std::fs::write(sibling(&file, ".new"), b"not ours").unwrap();
    assert_refused(&root, &file, "is not an unfinished find index");
    assert!(!sibling(&file, ".lock").exists());
}

#[test]
fn a_list_that_cannot_be_read_is_not_called_foreign() {
    let (_d, root, file) = setup();
    build_at(&root, &file).unwrap();
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o000)).unwrap();
    // Root reads every file, and then there is nothing to tell.
    if File::open(&file).is_ok() {
        return;
    }
    let err = build_at(&root, &file).unwrap_err().to_string();
    assert!(err.contains("Permission denied"), "{err}");
}

#[test]
fn a_list_is_never_written_into_a_git_work_tree() {
    for dot_git_is_a_file in [false, true] {
        let (d, root, _) = setup();
        let tree = d.path().join("tree");
        std::fs::create_dir_all(tree.join("sub")).unwrap();
        match dot_git_is_a_file {
            true => std::fs::write(tree.join(".git"), b"gitdir: x").unwrap(),
            false => std::fs::create_dir(tree.join(".git")).unwrap(),
        }
        for file in [tree.join("i.db"), tree.join("sub/i.db")] {
            assert_refused(&root, &file, "lies in a git work tree");
            assert!(!sibling(&file, ".lock").exists());
        }
        // The work tree itself, named with a slash, gets no lock inside it.
        let slashed = PathBuf::from(format!("{}/", tree.display()));
        assert_refused(&root, &slashed, "is not a find index");
        assert!(!tree.join(".lock").exists());
        // A link from outside does not hide the work tree.
        let link = d.path().join("link");
        symlink(tree.join("sub"), &link).unwrap();
        assert_refused(&root, &link.join("i.db"), "lies in a git work tree");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_link_that_leaves_the_named_file_system_is_refused() {
    let (d, root, _) = setup();
    let other = tempfile::tempdir_in("/dev/shm").unwrap();
    let here = d.path().metadata().unwrap().dev();
    assert_ne!(here, other.path().metadata().unwrap().dev(), "control");
    let link = d.path().join("link");
    symlink(other.path(), &link).unwrap();
    assert_refused(&root, &link.join("i.db"), "another file system");
    assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
    // Control: the folder named by its own path is taken.
    build_at(&root, &other.path().join("i.db")).unwrap();
}

/// An unmounted disk leaves an empty folder where the files were.
#[test]
fn a_scan_that_finds_nothing_does_not_replace_a_list_that_has_entries() {
    let (d, root, file) = setup();
    build_at(&root, &file).unwrap();
    // Control: empty over empty is taken.
    assert_eq!(build_at(&root, &file).unwrap(), 0);
    std::fs::write(root.join("x"), b"x").unwrap();
    build_at(&root, &file).unwrap();
    std::fs::remove_file(root.join("x")).unwrap();
    assert_refused(&root, &file, "holds nothing");
    assert!(!sibling(&file, ".new").exists());
    assert_eq!(build_at(&root, &d.path().join("first.db")).unwrap(), 0);
}

/// A child that was just forked shares the open lock file until it runs its program.
#[test]
fn the_lock_is_free_after_a_build_even_while_a_copy_of_its_handle_lives() {
    let (_d, root, file) = setup();
    let held = lock_build(&file).unwrap();
    let _copy = held.0.try_clone().unwrap();
    drop(held);
    build_at(&root, &file).unwrap();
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
    std::fs::remove_file(root.join("x")).unwrap();
    let locked = std::cell::Cell::new(false);
    let res = build(&root, &file, &|_| {
        if !locked.replace(true) {
            std::fs::set_permissions(&file, PermissionsExt::from_mode(0o000)).unwrap();
        }
        false
    });
    let unreadable = File::open(&file).is_err();
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o600)).unwrap();
    if unreadable {
        assert!(res.is_err(), "unreadable old list must fail closed");
    }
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
    }
}
