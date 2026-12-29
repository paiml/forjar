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
    let conn = Connection::open(&file).unwrap();
    let sql = "SELECT path, not_read FROM lost, snapshot";
    let named: (Vec<u8>, i64) = conn
        .query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(named, (bytes(&root.join("moves")).to_vec(), 1));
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
