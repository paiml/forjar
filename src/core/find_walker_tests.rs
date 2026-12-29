use super::*;
use std::os::unix::fs::MetadataExt;

#[test]
fn mount_point_slash_is_never_a_mirror() {
    // A btrfs subvolume root has root "/@" and mount point "/".
    let skips = parse_bind_mirrors("30 1 0:5 /@ / rw - btrfs /dev/sdc rw\n");
    assert!(skips.is_empty());
    // A repeated device number on mount point "/" is not a mirror either.
    let skips = parse_bind_mirrors(
        "20 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
         31 20 8:1 /@ / rw - btrfs /dev/sda1 rw\n",
    );
    assert!(!skips.contains(Path::new("/")));
}

#[test]
fn visit_returns_none_for_a_different_device_and_some_for_the_root_device() {
    let dir = tempfile::tempdir().unwrap();
    let child = dir.path().join("plain.txt");
    std::fs::write(&child, b"x").unwrap();
    let dev = std::fs::symlink_metadata(&child).unwrap().dev();
    let none = |_: &Path| false;
    assert!(visit(&child, &none, dev + 1, None).unwrap().is_none());
    let seen = visit(&child, &none, dev, None).unwrap();
    let (m, kind) = seen.expect("same device is recorded");
    assert_eq!(m.dev(), dev);
    assert_eq!(kind, EntryKind::File);
}

#[test]
fn opaque_store_names_are_opaque_under_any_parent() {
    assert!(is_opaque_store("sccache", None));
    assert!(is_opaque_store("target", Some("project")));
    assert!(is_opaque_store("node_modules", None));
    assert!(is_opaque_store("overlay2", Some("docker")));
    assert!(!is_opaque_store("targets", None));
    assert!(!is_opaque_store("src", Some("project")));
}

#[test]
fn objects_and_registry_are_opaque_only_under_their_owner_dir() {
    assert!(is_opaque_store("objects", Some(".git")));
    assert!(!is_opaque_store("objects", Some("src")));
    assert!(!is_opaque_store("objects", None));
    assert!(is_opaque_store("registry", Some(".cargo")));
    assert!(!is_opaque_store("registry", Some(".git")));
    assert!(!is_opaque_store("registry", None));
}

#[test]
fn bind_mirror_mount_points_decode_the_space_escape() {
    let mirrors = parse_bind_mirrors(concat!(
        "40 30 0:9 /srv /mnt/a\\040b rw - ext4 /dev/sdb1 rw\n",
        "41 30 0:10 /srv /srv/media\\040one rw - ext4 /dev/sdc1 rw\n",
    ));
    assert_eq!(mirrors.len(), 2, "{mirrors:?}");
    assert!(mirrors.contains(Path::new("/mnt/a b")), "{mirrors:?}");
    assert!(mirrors.contains(Path::new("/srv/media one")), "{mirrors:?}");
}

#[test]
fn decode_mount_path_restores_tab_newline_and_backslash() {
    assert_eq!(
        decode_mount_path(r"/srv/x\011y"),
        PathBuf::from("/srv/x\ty")
    );
    assert_eq!(
        decode_mount_path(r"/srv/x\012y"),
        PathBuf::from("/srv/x\ny")
    );
    assert_eq!(
        decode_mount_path(r"/srv/back\134slash"),
        PathBuf::from("/srv/back\\slash")
    );
}

#[test]
fn decode_mount_path_matches_whole_escapes_only() {
    // One character short of an escape, or one character off it, is left as is.
    assert_eq!(
        decode_mount_path(r"/a\04/b\041"),
        PathBuf::from(r"/a\04/b\041")
    );
    // A whole escape decodes; the digit after it stays.
    assert_eq!(decode_mount_path(r"/a\0400"), PathBuf::from("/a 0"));
    assert_eq!(decode_mount_path("/srv/media"), PathBuf::from("/srv/media"));
}
