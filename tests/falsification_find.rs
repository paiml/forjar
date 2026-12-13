//! Falsification tests for `forjar::core::find_walker` and `find_exclude` (GH-2071).
use forjar::core::find_walker::{parse_bind_mirrors, walk_root, EntryKind};
use std::{fs, io::Write, path::Path};

fn touch(base: &Path, rel: &str, body: &[u8]) {
    let p = base.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::File::create(&p).unwrap().write_all(body).unwrap();
}

#[test]
fn f06_walker_excludes_secrets_skips_mirrors_and_rolls_up_opaque_stores() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    touch(root, "src/app.rs", b"fn main() {}\n");
    touch(root, "target/debug/blob", b"artifact");
    touch(root, "mnt_mirror/data.bin", b"mirrored");
    let secrets = concat!(
        ".ssh/id_rsa,.gnupg/secring.gpg,.config/gh/hosts.yml,.netrc,.aws/credentials,",
        ".kube/config,.docker/config.json,.cargo/credentials.toml,.claude/.credentials.json,",
        "tls.pem,priv.key,cert.p12,.env.local,api_secret.txt,db_credential.json,",
        "auth_token.txt,id_ed25519,.mozilla/firefox/profile/cookies.sqlite"
    );
    for s in secrets.split(',') {
        touch(root, s, b"secret");
    }
    let mirror = root.join("mnt_mirror");
    let skips = parse_bind_mirrors(&format!(
        "20 1 8:1 / / rw - ext4 /dev/sda1 rw\n21 20 8:1 /sub {} ro - ext4 /dev/sda1 ro\n",
        mirror.display()
    ));
    assert!(skips.contains(&mirror));
    let entries = walk_root(root, &skips).unwrap();
    for s in secrets.split(',') {
        assert!(
            !entries.iter().any(|e| e.path == root.join(s)),
            "secret leaked: {s}"
        );
    }
    assert!(!entries.iter().any(|e| e.path.starts_with(&mirror)));
    let app = entries
        .iter()
        .find(|e| e.path == root.join("src/app.rs"))
        .unwrap();
    assert!(app.kind == EntryKind::File && app.logical_bytes > 0 && app.ino > 0 && app.nlink >= 1);
    let tgt = entries
        .iter()
        .find(|e| e.path == root.join("target"))
        .unwrap();
    assert_eq!(tgt.kind, EntryKind::OpaqueStore);
    assert!(!entries
        .iter()
        .any(|e| e.path == root.join("target/debug/blob")));
}

#[test]
fn f06_bind_mount_of_root_is_marked_by_duplicate_device_number() {
    // A bind of "/" keeps root "/" but repeats the device number of the first mount.
    let skips = parse_bind_mirrors(
        "20 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
         21 20 8:1 / /mnt/bind rw - ext4 /dev/sda1 rw\n\
         22 20 9:0 / /data rw - ext4 /dev/sdb1 rw\n",
    );
    assert!(skips.contains(Path::new("/mnt/bind")));
    assert!(!skips.contains(Path::new("/")));
    assert!(!skips.contains(Path::new("/data")));
}

#[test]
fn f06_skipped_or_secret_root_yields_no_entries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    touch(root, "src/app.rs", b"fn main() {}\n");
    let skipped: std::collections::HashSet<_> = [root.to_path_buf()].into_iter().collect();
    assert!(walk_root(root, &skipped).unwrap().is_empty());
    let secret_root = root.join(".ssh");
    touch(root, ".ssh/id_rsa", b"secret");
    let none = std::collections::HashSet::new();
    assert!(walk_root(&secret_root, &none).unwrap().is_empty());
}

#[test]
fn f06_unreadable_root_reports_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let file_root = dir.path().join("plain.txt");
    fs::write(&file_root, b"not a directory").unwrap();
    let none = std::collections::HashSet::new();
    let err = walk_root(&file_root, &none).unwrap_err().to_string();
    assert!(err.contains("read "), "unexpected error: {err}");
}
