use super::*;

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

#[test]
fn a_mounted_folder_is_traced_to_its_first_name() {
    let source = |p: &str| source_of(Path::new(p), TABLE);
    assert_eq!(source("/srv/copy"), Path::new("/src"));
    assert_eq!(source("/srv/copy/a/b"), Path::new("/src/a/b"));
    assert_eq!(source("/srv/my keys/sub"), Path::new("/home/ann/.ssh/sub"));
    assert!(is_excluded_secret_path(&source("/srv/my keys")));
    // A name that only starts like a mount point is not below it.
    assert_eq!(source("/srv/copy2"), Path::new("/srv/copy2"));
    assert_eq!(source_of(Path::new("/x"), ""), Path::new("/x"));
    // Of two mounts at one point, the later one is on top.
    let stacked = format!("{TABLE}33 1 8:2 /top /srv/copy rw - ext4 /dev/sda2 rw\n");
    assert_eq!(
        source_of(Path::new("/srv/copy"), &stacked),
        Path::new("/top")
    );
}

#[test]
fn a_secret_folder_stays_secret_under_the_name_of_its_mount() {
    let secret = |path: &str, root: &str| {
        let root = Path::new(root);
        is_secret(Path::new(path), root, &source_of(root, TABLE))
    };
    assert!(secret("/srv/my keys", "/srv/my keys"));
    assert!(secret("/srv/my keys/known_hosts", "/srv/my keys"));
    assert!(secret("/srv/copy/.env", "/srv/copy"));
    assert!(!secret("/srv/copy/known_hosts", "/srv/copy"));
    // `.claude` alone is not secret; the credentials file inside it is.
    let claude = Path::new("/home/ann/.claude");
    let (root, file) = (Path::new("/srv/c"), Path::new("/srv/c/auth.json"));
    assert!(!is_secret(root, root, claude));
    assert!(is_secret(file, root, claude));
}

#[test]
fn a_file_name_cannot_forge_a_row() {
    let shown = |name: &str| one_line(&Path::new("/d").join(name));
    assert_eq!(shown("a\nfile b\x1b[2J"), "/d/a\\nfile b\\u{1b}[2J");
    // The right-to-left mark is escaped; an ordinary dash, quote and accent are not.
    assert_eq!(shown("\u{202e}gpj.exe"), "/d/\\u{202e}gpj.exe");
    assert_eq!(shown("a – b’s é…"), "/d/a – b’s é…");
}
