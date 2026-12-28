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
    // macOS takes no name that is not UTF-8.
    let name: &[u8] = if cfg!(target_os = "macos") {
        b"d"
    } else {
        b"d\xff"
    };
    let path = root.join(OsStr::from_bytes(name));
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
    held.unlock().unwrap();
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
fn a_leftover_new_file_is_replaced_only_when_it_is_empty_or_a_list() {
    let (_d, root, file) = setup();
    let new = sibling(&file, ".new");
    File::create(&new).unwrap();
    build_at(&root, &file).unwrap();
    std::fs::copy(&file, &new).unwrap();
    build_at(&root, &file).unwrap();
    assert!(!new.exists());
    std::fs::write(&new, b"not ours").unwrap();
    assert_refused(&root, &file, "is not a find index");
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
    assert_refused(&root, &file, "is not a find index");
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

fn listed(file: &Path) -> Vec<WalkEntry> {
    let mut all = Vec::new();
    List::open(file)
        .unwrap()
        .each(&mut |e| {
            all.push(e);
            ControlFlow::Continue(())
        })
        .unwrap();
    all
}

#[test]
fn a_list_gives_back_the_entries_of_the_scan_in_its_order() {
    let (_d, root, file) = setup();
    std::fs::create_dir_all(root.join("p/target/x")).unwrap();
    for name in ["m", "a", "z", "p/b"] {
        std::fs::write(root.join(name), name).unwrap();
    }
    std::fs::write(root.join(OsStr::from_bytes(b"n\xff")), b"x").unwrap();
    symlink("m", root.join("link")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(root.join("sock")).unwrap();
    build_at(&root, &file).unwrap();
    let scanned = crate::core::find_walker::walk_root(&root, &Default::default()).unwrap();
    assert_eq!(listed(&file), scanned);
    for kind in [EntryKind::OpaqueStore, EntryKind::Symlink, EntryKind::Other] {
        assert!(
            scanned.iter().any(|e| e.kind == kind),
            "{kind:?} is planted"
        );
    }
}

fn refusal(list: &List, root: &Path, max_age: Option<u64>) -> (i32, String) {
    let e = list.age(root, max_age).unwrap_err();
    (e.exit_code(), e.to_string())
}

#[test]
fn an_old_list_and_a_list_of_another_place_are_refused_with_their_own_class() {
    let (d, root, file) = setup();
    build_at(&root, &file).unwrap();
    let date = |started: i64| {
        let conn = Connection::open(&file).unwrap();
        conn.execute("UPDATE snapshot SET started = ?1", [started])
            .unwrap();
        List::open(&file).unwrap()
    };
    let list = date(now() - 100);
    assert!((100..160).contains(&list.age(&root, None).unwrap()));
    assert!(list.age(&root, Some(1000)).is_ok());
    let (code, text) = refusal(&list, &root, Some(50));
    assert!(
        code == 5 && text.contains("more than 50 s"),
        "{code} {text}"
    );
    // The same folder under another name, as a bind mount shows it: the rows name the old one.
    let alias = d.path().join("alias");
    symlink(&root, &alias).unwrap();
    assert_eq!(refusal(&list, &alias, None).0, 5);
    let (code, text) = refusal(&list, d.path(), None);
    assert!(
        code == 5 && text.contains("is not a list of"),
        "{code} {text}"
    );
    for started in [now() + 1000, i64::MIN] {
        let (code, text) = refusal(&date(started), &root, None);
        assert!(code == 5 && text.contains("dated after"), "{code} {text}");
    }
}

/// Another disk under the same device number: the path and the number are as before.
#[test]
fn another_folder_or_file_system_at_the_same_path_is_refused() {
    let (d, root, file) = setup();
    build_at(&root, &file).unwrap();
    assert!(List::open(&file).unwrap().age(&root, None).is_ok());
    std::fs::rename(&root, d.path().join("away")).unwrap();
    std::fs::create_dir(&root).unwrap();
    let (code, text) = refusal(&List::open(&file).unwrap(), &root, None);
    assert!(
        code == 5 && text.contains("is not a list of"),
        "{code} {text}"
    );
    // Each part of the mark counts, the file system id among them.
    build_at(&root, &file).unwrap();
    let saved = mark(&root).unwrap();
    for part in 0..4 {
        let mut other: Vec<String> = saved.split(':').map(str::to_owned).collect();
        other[part].push('1');
        let conn = Connection::open(&file).unwrap();
        conn.execute("UPDATE snapshot SET mark = ?1", [other.join(":")])
            .unwrap();
        assert_eq!(refusal(&List::open(&file).unwrap(), &root, None).0, 5);
    }
}

#[test]
fn a_list_that_lost_rows_is_refused() {
    let (_d, root, file) = setup();
    for name in ["a", "b", "c"] {
        std::fs::write(root.join(name), b"x").unwrap();
    }
    for (lose, held) in [("rowid = 2", "2 of 3"), ("1", "0 of 3")] {
        build_at(&root, &file).unwrap();
        let conn = Connection::open(&file).unwrap();
        conn.execute(&format!("DELETE FROM entry WHERE {lose}"), [])
            .unwrap();
        let e = List::open(&file).map(drop).unwrap_err();
        assert_eq!(e.exit_code(), 1);
        assert!(e.to_string().contains(held), "{e}");
    }
}

#[test]
fn only_a_list_of_this_layout_is_read() {
    let (d, root, file) = setup();
    let code = |file: &Path| List::open(file).map(drop).unwrap_err().exit_code();
    assert_eq!(code(&file), 1, "nothing there");
    assert_eq!(code(d.path()), 1, "a folder");
    std::fs::write(&file, b"not ours").unwrap();
    assert_eq!(code(&file), 1);
    std::fs::remove_file(&file).unwrap();
    build_at(&root, &file).unwrap();
    let conn = Connection::open(&file).unwrap();
    conn.execute_batch("PRAGMA user_version = 0").unwrap();
    assert_eq!(code(&file), 5);
}

#[test]
fn a_list_that_cannot_be_read_says_so_to_a_reader() {
    let (_d, root, file) = setup();
    build_at(&root, &file).unwrap();
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o000)).unwrap();
    if File::open(&file).is_ok() {
        return;
    }
    let err = List::open(&file).map(drop).unwrap_err().to_string();
    assert!(err.contains("Permission denied"), "{err}");
}

#[test]
fn an_open_list_answers_with_the_old_rows_after_a_rebuild() {
    let (_d, root, file) = setup();
    std::fs::write(root.join("one"), b"x").unwrap();
    build_at(&root, &file).unwrap();
    let old = List::open(&file).unwrap();
    std::fs::write(root.join("two"), b"x").unwrap();
    build_at(&root, &file).unwrap();
    let mut rows = 0;
    old.each(&mut |_| {
        rows += 1;
        ControlFlow::Continue(())
    })
    .unwrap();
    assert_eq!((rows, listed(&file).len()), (1, 2));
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
    // Nor one that cannot tell how many it has.
    let conn = Connection::open(&file).unwrap();
    conn.execute("DROP TABLE snapshot", []).unwrap();
    assert_refused(&root, &file, "can not be read, so it is kept");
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
fn a_relative_root_is_refused() {
    let (_d, _root, file) = setup();
    assert_refused(Path::new("."), &file, "is not an absolute path");
    assert!(!sibling(&file, ".lock").exists());
}

/// Overwrites all of the list but its header, which still names it a list.
fn damage(file: &Path) {
    let mut held = std::fs::read(file).unwrap();
    held[100..].fill(0xff);
    std::fs::write(file, held).unwrap();
}

#[test]
fn an_unreadable_list_is_kept_when_the_scan_finds_nothing() {
    let (_d, root, file) = setup();
    std::fs::write(root.join("f"), b"x").unwrap();
    build_at(&root, &file).unwrap();
    damage(&file);
    std::fs::rename(root.join("f"), root.with_file_name("f")).unwrap();
    assert_refused(&root, &file, "can not be read, so it is kept");
    std::fs::rename(root.with_file_name("f"), root.join("f")).unwrap();
    assert_eq!(build_at(&root, &file).unwrap(), 1);
}

#[test]
fn a_new_file_that_another_program_put_there_is_neither_used_nor_removed() {
    let (d, root, file) = setup();
    std::fs::write(root.join("f"), b"x").unwrap();
    build_at(&root, &file).unwrap();
    let (before, new) = (std::fs::read(&file).unwrap(), sibling(&file, ".new"));
    let swap = |_: &Path| {
        std::fs::rename(&new, d.path().join("aside")).unwrap();
        std::fs::write(&new, b"of another").unwrap();
        false
    };
    let err = build(&root, &file, &swap).unwrap_err().to_string();
    assert!(err.contains("was replaced meanwhile"), "{err}");
    assert_eq!(std::fs::read(&new).unwrap(), b"of another");
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[test]
fn a_list_cut_short_by_a_few_bytes_is_refused() {
    let (_d, root, file) = setup();
    for i in 0..300 {
        std::fs::write(root.join(format!("f{i}")), b"x").unwrap();
    }
    build_at(&root, &file).unwrap();
    let whole = std::fs::read(&file).unwrap();
    assert!(List::open(&file).is_ok());
    for cut in [1, 7, 14, 4096] {
        std::fs::write(&file, &whole[..whole.len() - cut]).unwrap();
        let why = List::open(&file).err().unwrap().to_string();
        assert!(why.contains("not its saved length"), "cut {cut}: {why}");
    }
}

#[test]
fn a_list_with_leftovers_of_another_program_is_refused() {
    let (_d, root, file) = setup();
    build_at(&root, &file).unwrap();
    let link = file.with_extension("link");
    symlink(&file, &link).unwrap();
    for ext in ["-wal", "-journal"] {
        let left = sibling(&file, ext);
        std::fs::write(&left, b"").unwrap();
        for name in [&file, &link] {
            let why = List::open(name).err().unwrap().to_string();
            assert!(why.contains("another program"), "{why}");
        }
        std::fs::remove_file(&left).unwrap();
    }
    assert!(List::open(&link).is_ok());
}

#[test]
fn a_break_stops_the_reading() {
    let (_d, root, file) = setup();
    std::fs::write(root.join("a"), b"x").unwrap();
    std::fs::write(root.join("b"), b"x").unwrap();
    assert!(build_at(&root, &file).unwrap() > 1);
    let mut seen = 0;
    let mut first = |_| {
        seen += 1;
        ControlFlow::Break(())
    };
    List::open(&file).unwrap().each(&mut first).unwrap();
    assert_eq!(seen, 1);
}

#[test]
fn a_counter_above_the_signed_range_is_read_back() {
    let (_d, root, file) = setup();
    std::fs::write(root.join("a"), b"x").unwrap();
    build_at(&root, &file).unwrap();
    let mut saved = listed(&file).remove(0);
    saved.ino = u64::MAX;
    saved.dev = u64::MAX - 1;
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    put(&conn, &saved).unwrap();
    let back = conn.query_row("SELECT * FROM entry", [], entry).unwrap();
    assert_eq!((back.dev, back.ino), (u64::MAX - 1, u64::MAX));
}
