use super::*;
use nix::errno::Errno;
use std::cell::Cell;
use std::io::Error;

/// `root/keep/f` and `root/moves/g`.
fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    for (folder, name) in [("keep", "f"), ("moves", "g")] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        std::fs::write(root.join(folder).join(name), b"x").unwrap();
    }
    let file = dir.path().join("index.db");
    (dir, root, file)
}

/// Builds while `root/moves` is renamed just before the scan looks at it, and stays so.
fn build_while_a_folder_goes(root: &Path, file: &Path) -> Result<u64, ForjarError> {
    let (moves, away) = (root.join("moves"), root.with_file_name("away"));
    let renamed = Cell::new(false);
    build(root, file, &|p| {
        if p == moves && !renamed.replace(true) {
            std::fs::rename(&moves, &away).unwrap();
        }
        false
    })
}

#[test]
fn a_scan_that_lost_a_folder_keeps_the_list_that_is_there() {
    let (_d, root, file) = tree();
    assert_eq!(build(&root, &file, &|_| false).unwrap(), 4);
    let before = std::fs::read(&file).unwrap();
    let err = build_while_a_folder_goes(&root, &file).unwrap_err();
    assert!(err.to_string().contains("went away"), "{err}");
    assert_eq!(std::fs::read(&file).unwrap(), before);
    assert!(!sibling(&file, ".new").exists());
}

#[test]
fn a_first_list_is_written_and_says_that_it_is_incomplete() {
    let (_d, root, file) = tree();
    assert_eq!(build_while_a_folder_goes(&root, &file).unwrap(), 2);
    let list = List::open(&file).unwrap();
    assert_eq!(list.not_read(), [root.join("moves")]);
}

#[test]
fn a_path_past_the_system_limit_is_named_in_the_list() {
    let (_d, root, file) = tree();
    // Two chains of folders of 200 bytes, the second moved below the first: the full path then
    // passes 4096 bytes, which no single call could have made.
    let name = "n".repeat(200);
    let chain = |from: &Path| (0..13).fold(from.to_path_buf(), |p, _| p.join(&name));
    let side = root.with_file_name("side");
    std::fs::create_dir_all(chain(&root)).unwrap();
    std::fs::create_dir_all(chain(&side)).unwrap();
    std::fs::rename(side.join(&name), chain(&root).join("more")).unwrap();
    build(&root, &file, &|_| false).unwrap();
    let list = List::open(&file).unwrap();
    assert_eq!(list.not_read().len(), 1, "{:?}", list.not_read());
    let conn = Connection::open(&file).unwrap();
    conn.execute("DELETE FROM lost", []).unwrap();
    let err = List::open(&file).err().unwrap().to_string();
    assert!(err.contains("is damaged"), "{err}");
}

#[test]
fn only_a_lasting_reason_lets_a_short_list_take_the_place_of_a_full_one() {
    let of = |errno| vec![(PathBuf::from("/r/d"), Error::from_raw_os_error(errno))];
    let (denied, too_long) = (Errno::EACCES as i32, Errno::ENAMETOOLONG as i32);
    let (missing, io) = (Errno::ENOENT as i32, Errno::EIO as i32);
    for old in [false, true] {
        assert_eq!(refusal(&of(denied), old), None);
        assert_eq!(refusal(&of(too_long), old), None);
        let why = refusal(&of(io), old).expect("a disk error");
        assert!(why.contains("no list is written"), "{why}");
    }
    assert_eq!(refusal(&of(missing), false), None);
    assert!(refusal(&of(missing), true).is_some());
}

#[test]
fn a_file_that_another_program_writes_at_the_list_during_the_scan_stays() {
    let (_d, root, file) = tree();
    let write = |_: &Path| {
        std::fs::write(&file, b"of another").unwrap();
        false
    };
    let err = build(&root, &file, &write).unwrap_err().to_string();
    assert!(err.contains("is not a find index"), "{err}");
    assert_eq!(std::fs::read(&file).unwrap(), b"of another");
    assert!(!sibling(&file, ".new").exists());
}

#[test]
fn files_that_sqlite_would_delete_or_read_are_refused_and_stay() {
    for name in [".new-journal", ".new-wal", ".new-shm", "-journal", "-wal"] {
        let (_d, root, file) = tree();
        let other = sibling(&file, name);
        std::fs::write(&other, b"of another").unwrap();
        let err = build(&root, &file, &|_| false).unwrap_err().to_string();
        assert!(err.contains("left by another program"), "{name}: {err}");
        assert_eq!(std::fs::read(&other).unwrap(), b"of another", "{name}");
        assert!(!sibling(&file, ".lock").exists(), "{name}");
    }
}

#[test]
fn a_finished_list_that_is_named_like_a_leftover_stays() {
    let (d, root, file) = tree();
    let named = sibling(&file, ".new");
    build(&root, &named, &|_| false).unwrap();
    let before = std::fs::read(&named).unwrap();
    let err = build(&root, &file, &|_| false).unwrap_err().to_string();
    assert!(err.contains("is a finished list"), "{err}");
    assert_eq!(std::fs::read(&named).unwrap(), before);
    // One that was killed before its tables were made is a leftover.
    std::fs::remove_file(&named).unwrap();
    let conn = Connection::open(d.path().join("index.db.new")).unwrap();
    conn.execute_batch(&format!("PRAGMA application_id = {APP_ID}"))
        .unwrap();
    drop(conn);
    assert_eq!(build(&root, &file, &|_| false).unwrap(), 4);
}

#[test]
fn the_files_are_looked_at_again_under_the_lock() {
    let (_d, root, file) = tree();
    let tmp = sibling(&file, ".new");
    std::fs::write(&tmp, b"of another").unwrap();
    // `build` looks before the lock; this is the part after it.
    let err = build_locked(&root, &file, &tmp, &|_| false).unwrap_err();
    assert!(err.to_string().contains("is not a find index"), "{err}");
    assert_eq!(std::fs::read(&tmp).unwrap(), b"of another");
}

#[test]
fn a_new_file_is_never_opened_when_one_is_there() {
    let (_d, _root, file) = tree();
    std::fs::write(&file, b"of another").unwrap();
    let err = create_new(&file).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&file).unwrap(), b"of another");
}

/// A pipe can not be synced, so without the sync this rename would succeed.
#[test]
fn a_list_that_can_not_be_synced_is_not_put_in_place() {
    let (_d, _root, file) = tree();
    let tmp = sibling(&file, ".new");
    nix::unistd::mkfifo(&tmp, nix::sys::stat::Mode::S_IRWXU).unwrap();
    let made = OpenOptions::new().read(true).write(true).open(&tmp);
    assert!(put_in_place(&made.unwrap(), &tmp, &file).is_err());
    assert!(tmp.exists() && !file.exists());
}
