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
    let path = root.join(OsStr::from_bytes(b"d\xff"));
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
