//! What an inode pass counts and deletes: one disk, and each inode once.

use super::exec_unmeasured::run_reaper;
use super::inode_reach::{setup, Case, S};
use super::*;
use std::process::Command;
use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::Path};

fn old(path: &Path, days: &str) {
    let mut touch = Command::new("touch");
    let done = touch.args(["-d", days]).arg(path).status().unwrap();
    assert!(done.success());
}

type Disks = (S, S, [S; 2], [bool; 2], bool);
/// `one` is on another disk. (bytes, inodes, ages of `one` and `two`, both kept?, exit 0)
#[rustfmt::skip]
const DISKS: &[Disks] = &[
    ("10 10", "90 70", ["3 days ago", "2 days ago"], [true, false], true),
    ("90 70", "90 70", ["3 days ago", "2 days ago"], [false, true], true),
    // The bytes are met after `two`: from then on `one` frees nothing that is still needed.
    ("90 70", "90 90", ["2 days ago", "3 days ago"], [true, false], false),
];

#[test]
fn the_other_disk_is_only_for_bytes_still_needed() {
    for &(bytes, inodes, ages, kept, done) in DISKS {
        #[rustfmt::skip]
        let case: Case = ("disks", 40, 20, bytes, inodes, ("stat", "case \"$*\" in '-c %d '*/one) echo 999999 ;; *) PATH=/usr/bin:/bin exec stat \"$@\" ;; esac"), (1, done), "", "", "");
        let tmp = tempfile::tempdir().unwrap();
        let (script, stubs, dirs) = setup(tmp.path(), &case, |_, _| {});
        old(&dirs[0], ages[0]);
        old(&dirs[1], ages[1]);
        let (log, ok, _) = run_reaper(&script, &stubs);
        assert_eq!(ok, done, "{bytes}, {inodes}: {log}");
        assert_eq!([dirs[0].exists(), dirs[1].exists()], kept, "{log}");
        assert_eq!(log.contains("keep (not shown"), kept[0], "{log}");
    }
}

/// More rules: `one` again through a symlink, and a file nested below a name that is not UTF-8.
fn alias(r: &mut Resource, tmp: &Path) {
    std::os::unix::fs::symlink(tmp.join("src"), tmp.join("alias")).unwrap();
    for glob in ["alias/o*", "src/one/*/pl*"] {
        let mut rule = r.budget.reclaim[0].clone();
        rule.kind = ReclaimKind::Glob;
        rule.roots = vec![tmp.join(glob).display().to_string()];
        r.budget.reclaim.push(rule);
    }
}

/// An awk in a UTF-8 locale, unless the script itself asks for the C locale.
#[rustfmt::skip]
const UTF8: (S, S) = ("awk", "[ \"${LC_ALL-}\" = C ] || export LC_ALL=C.UTF-8; PATH=/usr/bin:/bin exec awk \"$@\"");
/// 8 inodes come free: 3 folders, 2 markers, a linked file, one with a newline, one a rule names twice.
#[rustfmt::skip]
const LINKS: &[Case] = &[
    ("one too few", 40, 100, "10 10", "89 70", UTF8, (0, false), "pressure", "inert", "needs 9 inodes freed, all eligible candidates hold 8;"),
    ("just enough", 40, 100, "10 10", "88 70", UTF8, (1, true), "ok", "effective", "reclaimed"),
];

#[test]
fn hard_links_are_counted_once_and_only_when_all_are_inside() {
    for case in LINKS {
        let &(what, .., expected, _, _, part) = case;
        let tmp = tempfile::tempdir().unwrap();
        let (script, stubs, dirs) = setup(tmp.path(), case, alias);
        let nested = dirs[0].join(OsStr::from_bytes(b"\xff"));
        std::fs::create_dir(&nested).unwrap();
        let shared = dirs[0].join("shared");
        let outside = dirs[0].join("linked-outside");
        let kept = nested.join("linked-outside");
        let (plain, odd) = (nested.join("plain"), dirs[0].join("a\nb"));
        for f in [&shared, &outside, &kept, &plain, &odd] {
            std::fs::write(f, "x").unwrap();
            old(f, "2 days ago");
        }
        std::fs::hard_link(&shared, dirs[1].join("shared")).unwrap();
        std::fs::hard_link(&outside, tmp.path().join("keep1")).unwrap();
        std::fs::hard_link(&kept, tmp.path().join("keep2")).unwrap();
        let (log, ok, _) = run_reaper(&script, &stubs);
        assert_eq!(ok, expected.1, "{what}: {log}");
        let gone = dirs.iter().filter(|d| !d.exists()).count();
        assert_eq!(gone.min(1), expected.0, "{what}: {log}");
        assert!(log.contains(part), "{what}: {log}");
    }
}
