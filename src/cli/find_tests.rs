use super::*;
use crate::core::find_walker::EntryKind;

/// /srv/copy shows /data/src of the device mounted whole at /data; /srv/keys shows a .ssh folder.
const TABLE: &str = "29 1 8:2 / / rw - ext4 /dev/sda2 rw\n\
     30 1 8:1 / /data rw - ext4 /dev/sda1 rw\n\
     31 1 8:1 /src /srv/copy rw - ext4 /dev/sda1 rw\n\
     32 1 8:2 /home/ann/.ssh /srv/my\\040keys rw - ext4 /dev/sda2 rw\n";

#[test]
fn a_named_root_that_is_a_bind_mirror_is_still_scanned() {
    let copy = PathBuf::from("/srv/copy");
    let from_parent = mirrors_below(Path::new("/srv"), TABLE);
    assert!(from_parent.contains(&copy), "control: it is a mirror");
    assert!(!mirrors_below(&copy, TABLE).contains(&copy));
}

/// Is `path` secret when `root`, shown by mount `id` of `table`, is scanned?
fn secret(table: &str, id: &str, root: &str, path: &str) -> bool {
    let names = Names::of(Path::new(root), id, table).expect("the mount is in the table");
    names.is_secret(Path::new(path))
}

#[test]
fn a_mounted_folder_is_traced_to_its_first_name() {
    let source = |id: &str, p: &str| Names::of(Path::new(p), id, TABLE).map(|n| n.source);
    assert_eq!(source("31", "/srv/copy/a/b"), Some("/src/a/b".into()));
    assert_eq!(
        source("32", "/srv/my keys/sub"),
        Some("/home/ann/.ssh/sub".into())
    );
    assert_eq!(source("29", "/srv"), Some("/srv".into()));
    // An unknown mount, or one that does not hold the root, is never guessed.
    assert_eq!(source("99", "/srv"), None);
    assert_eq!(source("", "/srv"), None);
    assert_eq!(source("31", "/srv"), None);
}

#[test]
fn a_secret_folder_stays_secret_under_the_name_of_its_mount() {
    assert!(secret(TABLE, "32", "/srv/my keys", "/srv/my keys"));
    assert!(secret(
        TABLE,
        "32",
        "/srv/my keys",
        "/srv/my keys/known_hosts"
    ));
    assert!(secret(TABLE, "31", "/srv/copy", "/srv/copy/.env"));
    assert!(!secret(TABLE, "31", "/srv/copy", "/srv/copy/known_hosts"));
    // `.claude` alone is not secret; the credentials file inside it is.
    let claude = format!("{TABLE}33 1 8:2 /home/ann/.claude /srv/c rw - ext4 /dev/sda2 rw\n");
    assert!(!secret(&claude, "33", "/srv/c", "/srv/c"));
    assert!(secret(&claude, "33", "/srv/c", "/srv/c/auth.json"));
}

#[test]
fn a_covered_mount_does_not_hide_the_secret_folder_above_it() {
    // 8:9 was mounted at /a/keys first; then a .ssh folder was mounted over /a.
    let table = "29 1 8:2 / / rw - ext4 /dev/sda2 rw\n\
         30 29 8:9 /x /a/keys rw - ext4 /dev/sdc1 rw\n\
         31 29 8:2 /home/ann/.ssh /a rw - ext4 /dev/sda2 rw\n";
    assert!(secret(table, "31", "/a/keys", "/a/keys/known_hosts"));
}

#[test]
fn a_folder_is_secret_when_another_mount_shows_it_as_secret() {
    // A disk of its own at ~/.ssh, and a folder of /data shown as ~/.gnupg.
    let table = "29 1 8:2 / / rw - ext4 /dev/sda2 rw\n\
         30 29 8:9 / /home/ann/.ssh rw - ext4 /dev/sdc1 rw\n\
         31 29 8:9 / /srv/copy rw - ext4 /dev/sdc1 rw\n\
         32 29 8:1 / /data rw - ext4 /dev/sda1 rw\n\
         33 29 8:1 /g /home/ann/.gnupg rw - ext4 /dev/sda1 rw\n";
    assert!(secret(table, "31", "/srv/copy", "/srv/copy"));
    assert!(secret(table, "32", "/data", "/data/g/pubring.kbx"));
    assert!(!secret(table, "32", "/data", "/data/h/pubring.kbx"));
}

fn entry(path: &str) -> WalkEntry {
    WalkEntry {
        path: path.into(),
        parent: PathBuf::new(),
        dev: 1,
        ino: 2,
        allocated_bytes: 0,
        logical_bytes: 0,
        nlink: 1,
        mtime: 7,
        uid: 1000,
        kind: EntryKind::File,
    }
}

#[test]
fn a_match_that_a_mount_shows_under_a_harmless_name_is_not_printed() {
    let table = format!("{TABLE}33 1 8:2 /home/ann/.claude /srv/c rw - ext4 /dev/sda2 rw\n");
    let names = Names::of(Path::new("/srv/c"), "33", &table).expect("the mount is in the table");
    let entries = ["sessions", "auth.json", "other"].map(|n| entry(&format!("/srv/c/{n}")));
    let mut out = Vec::new();
    print_matches(
        &mut out,
        &entries,
        &Query::parse("s").unwrap(),
        &names,
        false,
    )
    .unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "file    /srv/c/sessions\n");
}

#[test]
fn a_secret_folder_is_found_when_the_top_of_its_disk_is_not_mounted() {
    let table = "29 1 8:2 / / rw - ext4 /dev/sda2 rw\n\
         30 29 8:9 /ann/.ssh /srv/k rw - ext4 /dev/sdc1 rw\n";
    assert!(secret(table, "30", "/srv/k", "/srv/k/known_hosts"));
    assert!(!secret(table, "29", "/srv", "/srv/known_hosts"));
}

#[test]
fn a_file_name_cannot_forge_a_row() {
    let shown = |name: &str| one_line(&Path::new("/d").join(name));
    assert_eq!(shown("a\nfile b\x1b[2J"), "/d/a\\nfile b\\u{1b}[2J");
    // The right-to-left mark is escaped; an ordinary dash, quote and accent are not.
    assert_eq!(shown("\u{202e}gpj.exe"), "/d/\\u{202e}gpj.exe");
    assert_eq!(shown("a – b’s é…"), "/d/a – b’s é…");
}

#[test]
fn a_json_row_says_when_its_path_is_not_the_real_name() {
    use std::os::unix::ffi::OsStringExt;
    let mut e = entry("/d/a\nb");
    let parse = |e: &WalkEntry| serde_json::from_str::<serde_json::Value>(&row(e, true)).unwrap();
    let want = serde_json::json!({"path": "/d/a\nb", "path_lossy": false, "kind": "file", "mtime": 7, "uid": 1000});
    assert_eq!(parse(&e), want);
    assert_eq!(row(&e, true).lines().count(), 1);
    e.path = std::ffi::OsString::from_vec(b"/d/\xff".to_vec()).into();
    assert_eq!(parse(&e)["path_lossy"], true);
}
