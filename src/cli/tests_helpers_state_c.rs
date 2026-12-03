//! forjar#1614: strict loader of a target generation, with plain files and
//! unreadable directories beside the machines.

use super::helpers_state::*;
use super::tests_helpers_state_b::make_lock;

// forjar#1614: a generation directory also holds plain files copied from the
// state root. Only directories are machines; a file is never read as one.

#[test]
fn load_generation_locks_strict_ignores_plain_files_beside_machines() {
    let dir = tempfile::tempdir().unwrap();
    let m1 = dir.path().join("m1");
    std::fs::create_dir_all(&m1).unwrap();
    let yaml = serde_yaml_ng::to_string(&make_lock("m1")).unwrap();
    std::fs::write(m1.join("state.lock.yaml"), &yaml).unwrap();
    std::fs::write(dir.path().join("forjar.lock.yaml"), "schema: \"1.0\"\n").unwrap();
    std::fs::write(dir.path().join("destroy-log.jsonl"), "").unwrap();

    let locks = load_generation_locks_strict(dir.path(), None).unwrap();
    assert!(locks.contains_key("m1"));
    assert_eq!(locks.len(), 1, "plain files are not machines");
}

#[test]
fn load_generation_locks_strict_skips_file_named_like_machine() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("m2"), "not a machine").unwrap();

    let locks = load_generation_locks_strict(dir.path(), None).unwrap();
    assert!(locks.is_empty(), "a file named like a machine is skipped");
}

#[cfg(unix)]
#[test]
fn load_generation_locks_strict_skips_symlink_named_like_machine() {
    let dir = tempfile::tempdir().unwrap();
    // The link points at a real machine lock; a followed link would load as m3.
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let yaml = serde_yaml_ng::to_string(&make_lock("m3")).unwrap();
    std::fs::write(elsewhere.join("state.lock.yaml"), &yaml).unwrap();
    let gen = dir.path().join("gen");
    std::fs::create_dir_all(&gen).unwrap();
    std::os::unix::fs::symlink(&elsewhere, gen.join("m3")).unwrap();

    let locks = load_generation_locks_strict(&gen, None).unwrap();
    assert!(!locks.contains_key("m3"), "a symlink named like a machine is skipped");
}

#[test]
fn load_generation_locks_strict_missing_generation_dir_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let locks = load_generation_locks_strict(&dir.path().join("absent"), None).unwrap();
    assert!(locks.is_empty(), "a generation directory that does not exist holds nothing");
}

// forjar#1614: a generation directory that exists but cannot be read must
// refuse undo, not read as "holds nothing".

#[cfg(unix)]
#[test]
fn load_generation_locks_strict_refuses_unreadable_generation_dir() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let gen = dir.path().join("gen");
    std::fs::create_dir_all(&gen).unwrap();
    std::fs::set_permissions(&gen, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads a mode-000 directory anyway, so the refusal cannot be seen
    // there. Running as uid 0 skips this test; that is said here and printed.
    if std::fs::read_dir(&gen).is_ok() {
        std::fs::set_permissions(&gen, std::fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!("skipped: running as uid 0, mode 000 is readable by root");
        return;
    }
    let result = load_generation_locks_strict(&gen, None);
    std::fs::set_permissions(&gen, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(result.is_err(), "an unreadable generation directory refuses undo");
}
