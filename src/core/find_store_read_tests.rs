use super::tests::{build_at, setup};
use super::*;
use std::ffi::OsStr;
use std::os::unix::fs::{symlink, PermissionsExt};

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
