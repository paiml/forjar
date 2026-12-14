//! Falsification tests for `forjar::core::find_walker` and `find_exclude` (GH-2071).
use forjar::core::find_walker::parse_bind_mirrors;
#[cfg(unix)]
use forjar::core::find_walker::{walk_root, EntryKind};
use std::path::Path;
#[cfg(unix)]
use std::{fs, io::Write};

// `walk_root` is a Unix-only walker; on other platforms it is a stub that errors.
#[cfg(unix)]
fn touch(base: &Path, rel: &str, body: &[u8]) {
    let p = base.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::File::create(&p).unwrap().write_all(body).unwrap();
}

#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn f06_skipped_or_secret_root_yields_no_entries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    touch(root, "src/app.rs", b"fn main() {}\n");
    let skipped: std::collections::HashSet<_> = [root.to_path_buf()].into_iter().collect();
    assert!(walk_root(root, &skipped).unwrap().is_empty());
    // The root is excluded by its own name ("credential" in the name). Its child name is not
    // secret, so only the root check can make this walk return nothing.
    let secret_root = root.join("api_credentials");
    touch(&secret_root, "notes.txt", b"ordinary child");
    let none = std::collections::HashSet::new();
    assert!(walk_root(&secret_root, &none).unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn f06_root_that_is_a_regular_file_reports_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let file_root = dir.path().join("plain.txt");
    fs::write(&file_root, b"not a directory").unwrap();
    let none = std::collections::HashSet::new();
    let err = walk_root(&file_root, &none).unwrap_err().to_string();
    assert!(err.contains("read "), "unexpected error: {err}");
}

#[cfg(unix)]
#[test]
fn f06_symlinked_root_on_the_same_device_is_walked() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    touch(root, "real/src/app.rs", b"fn main() {}\n");
    std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
    let none = std::collections::HashSet::new();
    let entries = walk_root(&root.join("link"), &none).unwrap();
    let app = entries
        .iter()
        .find(|e| e.path == root.join("link/src/app.rs"))
        .expect("symlinked root is walked through its target");
    assert_eq!(app.kind, EntryKind::File);
}

#[cfg(unix)]
#[test]
fn f06_symlink_root_into_a_skipped_directory_yields_no_entries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    touch(root, "real/notes.txt", b"ordinary");
    let target = fs::canonicalize(root.join("real")).unwrap();
    std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
    let skipped: std::collections::HashSet<_> = [target].into_iter().collect();
    assert!(walk_root(&root.join("link"), &skipped).unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn f06_symlink_root_into_a_secret_directory_yields_no_entries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    touch(root, ".ssh/notes.txt", b"ordinary child of a secret dir");
    std::os::unix::fs::symlink(root.join(".ssh"), root.join("link")).unwrap();
    let none = std::collections::HashSet::new();
    assert!(walk_root(&root.join("link"), &none).unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn f06_dangling_root_reports_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::os::unix::fs::symlink(root.join("missing"), root.join("dangling")).unwrap();
    let none = std::collections::HashSet::new();
    assert!(walk_root(&root.join("dangling"), &none).is_err());
}

#[cfg(unix)]
#[test]
fn f06_walker_keeps_browser_named_source_paths_and_excludes_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let kept_sources = [
        "src/chromium/mod.rs",
        "vendor/firefox/lib.rs",
        "crates/google-chrome/Cargo.toml",
        "src/http/cookies/mod.rs",
        "src/network/cookies/mod.rs",
        "src/default/cookies/mod.rs",
        "src/profile_1/cookies.rs",
        "src/guest_profile/cookies.rs",
    ];
    for rel in kept_sources {
        touch(root, rel, b"// source\n");
    }
    let excluded_profiles = [
        ".config/chromium/Default/Cookies",
        ".config/chromium/Default/Preferences",
        ".config/google-chrome/Default/Login Data",
        ".config/google-chrome/Default/Network/Cookies",
        ".config/microsoft-edge/Default/Cookies",
        ".mozilla/firefox/abc.default/key4.db",
        ".mozilla/firefox/abc.default/logins.json",
        ".mozilla/firefox/abc.default/cookies.sqlite",
        "snap/firefox/common/firefox/prefs.js",
        "snap/chromium/common/chromium/Default/Login Data",
        "backup/cookies.sqlite",
        "backup/Login Data",
        "backup/key4.db",
        "backup/logins.json",
        "backup/Default/Network/Cookies",
        "backup/Profile 1/Cookies",
        "backup/chromium/Default/Cookies",
        "backup/google-chrome-beta/Default/Cookies",
        "backup/Brave-Browser/Default/Cookies",
        "backup/Microsoft Edge/Default/Cookies",
    ];
    for rel in excluded_profiles {
        touch(root, rel, b"secret");
    }
    let none = std::collections::HashSet::new();
    let entries = walk_root(root, &none).unwrap();
    for rel in kept_sources {
        assert!(
            entries.iter().any(|e| e.path == root.join(rel)),
            "browser-named source path dropped: {rel}"
        );
    }
    for rel in excluded_profiles {
        assert!(
            !entries.iter().any(|e| e.path == root.join(rel)),
            "browser profile secret leaked: {rel}"
        );
    }
}
