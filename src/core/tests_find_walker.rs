//! Tests for the same-device find walker (issue #2112).

use crate::core::find_exclude::is_excluded_secret_path;
use crate::core::find_walker::{parse_bind_mirrors, walk_root};
use std::collections::HashSet;
use std::path::PathBuf;

#[test]
fn duplicate_device_number_marks_bind_of_whole_filesystem() {
    // Both /mnt/data and /srv/data bind the root of device 8:1, so the second
    // one is a bind mirror even though its root field is "/".
    let mountinfo = "\
36 35 8:1 / /mnt/data rw,noatime shared:1 - ext4 /dev/sda1 rw
37 35 8:1 / /srv/data rw,noatime shared:1 - ext4 /dev/sda1 rw
38 35 8:2 / /var/cache rw shared:2 - ext4 /dev/sdb1 rw
";
    let mirrors = parse_bind_mirrors(mountinfo);
    assert!(mirrors.contains(&PathBuf::from("/srv/data")), "{mirrors:?}");
    assert!(
        !mirrors.contains(&PathBuf::from("/mnt/data")),
        "{mirrors:?}"
    );
    assert!(
        !mirrors.contains(&PathBuf::from("/var/cache")),
        "{mirrors:?}"
    );
}

#[test]
fn skipped_root_yields_no_entries() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("a.txt"), b"x").expect("write");
    let skip: HashSet<PathBuf> = [dir.path().to_path_buf()].into_iter().collect();
    let entries = walk_root(dir.path(), &skip).expect("walk");
    assert!(entries.is_empty(), "skipped root was walked: {entries:?}");
}

#[test]
fn secret_named_root_yields_no_entries() {
    let dir = tempfile::tempdir().expect("tempdir");
    // `.kdbx` is excluded by the file-name extension rule, not by a secret
    // directory component, so the child below is not excluded on its own.
    let root = dir.path().join("vault.kdbx");
    std::fs::create_dir(&root).expect("mkdir");
    std::fs::write(root.join("a.txt"), b"x").expect("write");
    assert!(
        is_excluded_secret_path(&root),
        "precondition: root must be a secret path"
    );
    let entries = walk_root(&root, &HashSet::new()).expect("walk");
    assert!(entries.is_empty(), "secret root was walked: {entries:?}");
}

#[test]
fn unreadable_root_is_an_error_not_an_empty_walk() {
    let dir = tempfile::tempdir().expect("tempdir");
    // A regular file: stat succeeds but read_dir fails with ENOTDIR.
    let file = dir.path().join("plain.txt");
    std::fs::write(&file, b"x").expect("write");
    let result = walk_root(&file, &HashSet::new());
    assert!(result.is_err(), "unreadable root returned Ok: {result:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn entries_are_only_taken_from_the_root_device() {
    use std::os::unix::fs::MetadataExt;
    let root = std::path::Path::new("/dev");
    let Ok(root_meta) = std::fs::symlink_metadata(root) else {
        eprintln!("skip: /dev not present");
        return;
    };
    let root_dev = root_meta.dev();
    let foreign_children = std::fs::read_dir(root).map_or(0, |rd| {
        rd.flatten()
            .filter(|e| std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.dev() != root_dev))
            .count()
    });
    if foreign_children == 0 {
        eprintln!("skip: /dev has no child on another device");
        return;
    }
    let entries = walk_root(root, &HashSet::new()).expect("walk /dev");
    let foreign: Vec<PathBuf> = entries
        .iter()
        .filter(|e| e.dev != root_dev)
        .map(|e| e.path.clone())
        .collect();
    assert!(
        foreign.is_empty(),
        "entries from another device: {foreign:?}"
    );
}
