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

#[cfg(unix)]
#[test]
fn an_entry_that_a_mount_shows_as_secret_or_a_second_time_is_not_printed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for folder in ["twice", "box"] {
        std::fs::create_dir(root.join(folder)).unwrap();
    }
    for name in ["auth.json", "settings", "other", "twice/set", "box/set"] {
        std::fs::write(root.join(name), b"x").unwrap();
    }
    // The scanned folder is also ~/.claude, `twice` shows a folder again, `box` is a token folder.
    let at = root.display();
    let table = format!(
        "{TABLE}33 1 8:2 /home/ann/.claude {at} rw - ext4 /dev/sda2 rw\n\
         34 1 8:2 /other {at}/twice rw - ext4 /dev/sda2 rw\n\
         35 1 8:2 /home/ann/.claude/box /srv/my-tokens rw - ext4 /dev/sda2 rw\n"
    );
    let names = Names::of(&root, "33", &table).expect("the mount is in the table");
    let mut out = Vec::new();
    scan(&mut out, &names, &Query::parse("t").unwrap(), false).unwrap();
    let text = String::from_utf8(out).unwrap();
    let mut rows: Vec<_> = text.lines().collect();
    rows.sort_unstable();
    let want = ["other", "settings"].map(|n| format!("file    {at}/{n}"));
    assert_eq!(rows, want);
}

/// A writer that hands each write to a closure.
struct Each<F: FnMut(&[u8]) -> std::io::Result<usize>>(F);

impl<F: FnMut(&[u8]) -> std::io::Result<usize>> Write for Each<F> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        (self.0)(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(unix)]
#[test]
fn a_scan_prints_while_it_reads_and_ends_at_a_failed_write() {
    let dir = tempfile::tempdir().unwrap();
    // One folder still waits to be read when the entry in the other one is written.
    for folder in ["d1", "d2"] {
        std::fs::create_dir(dir.path().join(folder)).unwrap();
        std::fs::write(dir.path().join(folder).join("a"), b"x").unwrap();
    }
    let names = Names::of(dir.path(), "1", "1 0 0:0 / / rw").unwrap();
    let all = Query::parse("a").unwrap();
    let mut writes = 0;
    let mut closed = Each(|_: &[u8]| {
        writes += 1;
        Err(ErrorKind::BrokenPipe.into())
    });
    assert!(scan(&mut closed, &names, &all, false).is_ok());
    assert_eq!(writes, 1, "nothing is written after the first failure");
    let mut full = Each(|_: &[u8]| Err(ErrorKind::StorageFull.into()));
    let error = scan(&mut full, &names, &all, false).unwrap_err();
    assert!(error.to_string().contains("write stdout"), "{error}");
    // The first row removes both folders: a scan that had read them already would print two.
    let mut rows = 0;
    let mut first = Each(|bytes: &[u8]| {
        rows += bytes.iter().filter(|b| **b == b'\n').count();
        let _ = std::fs::remove_dir_all(dir.path());
        Ok(bytes.len())
    });
    assert!(scan(&mut first, &names, &all, false).is_ok());
    assert_eq!(rows, 1);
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

#[cfg(unix)]
#[test]
fn a_saved_list_leaves_out_second_copies_and_renamed_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let (root, db) = (dir.path().join("root"), dir.path().join("index.db"));
    std::fs::create_dir_all(root.join("twice")).unwrap();
    for name in ["auth.json", "settings", "twice/t"] {
        std::fs::write(root.join(name), b"x").unwrap();
    }
    // The folder is also shown as ~/.claude, and `twice` shows a folder a second time.
    let at = root.display();
    let table = format!(
        "{TABLE}33 1 8:2 /home/ann/.claude {at} rw - ext4 /dev/sda2 rw\n\
         35 1 8:2 /other {at}/twice rw - ext4 /dev/sda2 rw\n"
    );
    let names = Names::of(&root, "33", &table).expect("the mount is in the table");
    assert_eq!(save(&names, &db).unwrap(), 1, "only `settings`");
}

#[cfg(unix)]
#[test]
fn a_saved_row_is_judged_by_the_names_of_today() {
    let dir = tempfile::tempdir().unwrap();
    let (root, db) = (dir.path().join("root"), dir.path().join("index.db"));
    std::fs::create_dir(&root).unwrap();
    for name in ["auth.json", "settings"] {
        std::fs::write(root.join(name), b"x").unwrap();
    }
    let at = root.display().to_string();
    let names = |source: &str| {
        let table = format!("{TABLE}33 1 8:2 {source} {at} rw - ext4 /dev/sda2 rw\n");
        Names::of(&root, "33", &table).expect("the mount is in the table")
    };
    save(&names("/srv/plain"), &db).unwrap();
    // Later the same folder is also shown as ~/.claude.
    let today = names("/home/ann/.claude");
    let args = FindArgs {
        terms: vec![],
        root: root.clone(),
        json: false,
        db: None,
        max_age: None,
    };
    let query = Query::parse("kind:file").unwrap();
    let mut out = Vec::new();
    from_list(&mut out, &today, &db, &query, &args).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("settings"), "{out}");
    assert!(!out.contains("auth.json"), "{out}");
}

/// The folder `vault` is later also shown as `/run/secrets`; the file in it has a harmless name.
#[cfg(unix)]
#[test]
fn nothing_below_a_folder_that_became_secret_is_printed() {
    let dir = tempfile::tempdir().unwrap();
    let (root, db) = (dir.path().join("root"), dir.path().join("index.db"));
    std::fs::create_dir_all(root.join("vault/deep")).unwrap();
    for name in ["vault/deep/pw", "open"] {
        std::fs::write(root.join(name), b"x").unwrap();
    }
    assert_eq!(rows_under_mounts(&root, &db, "").len(), 2);
    let rows = "40 1 8:2 /srv/plain/vault /run/secrets rw - ext4 /dev/sda2 rw\n";
    let shown = rows_under_mounts(&root, &db, rows);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(shown[0].ends_with("open"), "{shown:?}");
}

/// What the list of `root` prints today, when `rows` are the mounts made since it was saved.
#[cfg(unix)]
fn rows_under_mounts(root: &Path, db: &Path, rows: &str) -> Vec<String> {
    let at = root.display();
    let base = format!("{TABLE}33 1 8:2 /srv/plain {at} rw - ext4 /dev/sda2 rw\n");
    let names = |table: &str| Names::of(root, "33", table).expect("the mount is in the table");
    save(&names(&base), db).unwrap();
    let args = FindArgs {
        terms: vec![],
        root: root.to_path_buf(),
        json: false,
        db: None,
        max_age: None,
    };
    let (mut out, query) = (Vec::new(), Query::parse("kind:file").unwrap());
    from_list(
        &mut out,
        &names(&format!("{base}{rows}")),
        db,
        &query,
        &args,
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    let below = format!("file    {at}/");
    let mut found: Vec<_> = text
        .lines()
        .filter_map(|l| l.strip_prefix(&below))
        .collect();
    found.sort_unstable();
    found.into_iter().map(str::to_owned).collect()
}

#[cfg(unix)]
#[test]
fn a_saved_row_under_a_mount_made_later_is_not_printed() {
    let dir = tempfile::tempdir().unwrap();
    let top = dir.path().canonicalize().unwrap();
    let (root, db) = (top.join("root"), top.join("index.db"));
    for folder in ["box/deep", "boxes"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let all = ["box/deep/old", "box/old", "boxes/near", "one", "top"];
    for name in all {
        std::fs::write(root.join(name), b"x").unwrap();
    }
    let at = root.display();
    assert_eq!(rows_under_mounts(&root, &db, ""), all, "control");
    // Another folder of the disk now lies on `box`, and a file of it on `one`.
    let mounts = format!(
        "34 33 8:2 /other {at}/box rw - ext4 /dev/sda2 rw\n\
         35 33 8:2 /other/x {at}/one rw - ext4 /dev/sda2 rw\n"
    );
    assert_eq!(
        rows_under_mounts(&root, &db, &mounts),
        ["boxes/near", "top"]
    );
    // The table also names mounts that a later mount covers. This one shows nothing today.
    let covered = format!("36 1 8:77 / {at}/box rw - ext4 /dev/sdz1 rw\n");
    assert_eq!(rows_under_mounts(&root, &db, &covered), all);
}

/// `/proc` is a file system of its own on every Linux machine.
#[cfg(target_os = "linux")]
#[test]
fn another_file_system_covers_what_was_listed_below_it() {
    let covered = names_at(Path::new("/")).unwrap().covered().unwrap();
    assert!(covered.contains(Path::new("/proc")), "{covered:?}");
    assert!(!covered.contains(Path::new("/")), "{covered:?}");
    let below = names_at(Path::new("/proc")).unwrap().covered().unwrap();
    assert!(
        !below.contains(Path::new("/proc")),
        "the root covers nothing"
    );
}
