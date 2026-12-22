use super::*;

#[test]
fn a_named_root_that_is_a_bind_mirror_is_still_scanned() {
    // /srv/copy shows /data/src of the same device that is mounted whole at /data.
    let table = "30 1 8:1 / /data rw - ext4 /dev/sda1 rw\n\
                 31 1 8:1 /src /srv/copy rw - ext4 /dev/sda1 rw\n";
    let copy = PathBuf::from("/srv/copy");
    let from_parent = mirrors_below(Path::new("/srv"), table);
    assert!(from_parent.contains(&copy), "control: it is a mirror");
    assert!(!mirrors_below(&copy, table).contains(&copy));
}

#[cfg(unix)]
#[test]
fn a_file_name_cannot_forge_a_row_and_a_lossy_path_is_marked() {
    use crate::core::find_walker::EntryKind;
    use std::os::unix::ffi::OsStrExt;
    let row = |name: &[u8], json: bool| {
        let e = WalkEntry {
            path: Path::new("/d").join(std::ffi::OsStr::from_bytes(name)),
            parent: PathBuf::from("/d"),
            dev: 1,
            ino: 2,
            allocated_bytes: 0,
            logical_bytes: 0,
            nlink: 1,
            mtime: 5,
            uid: 7,
            kind: EntryKind::File,
        };
        let mut out = Vec::new();
        write_row(&mut out, &e, json).unwrap();
        String::from_utf8(out).unwrap()
    };
    assert_eq!(
        row(b"a\nfile b\x1b[2J", false),
        "file    /d/a\\nfile b\\u{1b}[2J\n"
    );
    // The right-to-left mark is escaped; an ordinary dash, quote and accent are not.
    assert_eq!(
        row("\u{202e}gpj.exe".as_bytes(), false),
        "file    /d/\\u{202e}gpj.exe\n"
    );
    assert_eq!(
        row("a – b’s é…".as_bytes(), false),
        "file    /d/a – b’s é…\n"
    );
    let good: serde_json::Value = serde_json::from_str(&row(b"a\nb", true)).unwrap();
    assert_eq!(good["path"], "/d/a\nb");
    assert_eq!(good["path_lossy"], false);
    let bad: serde_json::Value = serde_json::from_str(&row(b"a\xff", true)).unwrap();
    assert_eq!(bad["path_lossy"], true);
}
