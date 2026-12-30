//! Unit tests of the reading of two commits.

use super::*;

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp folder");
    git(dir.path(), &["init", "-q"]);
    dir
}

fn git(dir: &Path, args: &[&str]) {
    let out = git_in(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}");
}

fn commit(dir: &Path, name: &str, content: &str) {
    std::fs::write(dir.join(name), content).expect("write");
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", name]);
}

#[test]
fn both_commits_are_counted() {
    let dir = repo();
    commit(dir.path(), "a.sh", "1\n");
    commit(dir.path(), "run", "#!/bin/bash\n");
    let report = measure(dir.path(), "HEAD~1", "HEAD")
        .expect("measured")
        .report;
    assert_eq!((report.base_files, report.base_lines), (1, 1));
    assert_eq!((report.head_files, report.head_lines), (2, 2));
}

#[test]
fn what_cannot_be_read_is_an_error() {
    let dir = repo();
    commit(dir.path(), "a.sh", "1\n");
    let why = |base: &str| {
        measure(dir.path(), base, "HEAD")
            .expect_err(base)
            .into_message()
    };
    assert!(why("nope").contains("unknown ref"));
    git(dir.path(), &["tag", "first"]);
    git(dir.path(), &["checkout", "-q", "--orphan", "other"]);
    commit(dir.path(), "b.sh", "2\n");
    assert!(why("first").contains("no merge base"));
    let empty = tempfile::tempdir().expect("temp folder");
    let outside = measure(empty.path(), "HEAD", "HEAD")
        .expect_err("no repository")
        .into_message();
    assert!(outside.contains("not a git repository"));
}

#[test]
fn a_shallow_clone_is_not_measured() {
    let dir = repo();
    commit(dir.path(), "a.sh", "1\n");
    commit(dir.path(), "b.sh", "2\n");
    let clone = tempfile::tempdir().expect("temp folder");
    let url = format!("file://{}", dir.path().display());
    git(clone.path(), &["clone", "-q", "--depth=1", &url, "."]);
    let why = measure(clone.path(), "HEAD", "HEAD").expect_err("shallow");
    assert!(why.message().contains("shallow"), "{why}");
    assert_eq!(why.exit_code(), 2);
}

#[cfg(unix)]
#[test]
fn a_symlink_with_a_shell_name_and_an_executable_with_a_dot_are_new_files() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let dir = repo();
    commit(dir.path(), "old.sh", "1\n2\n");
    let path = |name: &str| dir.path().join(name);
    std::fs::rename(path("old.sh"), path("old.txt")).expect("move");
    symlink("old.txt", path("old.sh")).expect("link");
    std::fs::write(path("deploy.v2"), "#!/bin/bash\n").expect("write");
    std::fs::set_permissions(path("deploy.v2"), PermissionsExt::from_mode(0o755)).expect("mode");
    commit(dir.path(), "plain.v2", "#!/bin/bash\n");
    let report = measure(dir.path(), "HEAD~1", "HEAD")
        .expect("measured")
        .report;
    let refused: Vec<_> = report.refused.iter().map(|r| text(&r.path)).collect();
    assert_eq!(refused, ["deploy.v2", "old.sh// (symlink)"]);
    let same = measure(dir.path(), "HEAD", "HEAD").expect("measured");
    assert!(same.report.passes());
    std::fs::rename(path("old.sh"), path("moved.sh")).expect("move");
    commit(dir.path(), "plain.v2", "#!/bin/bash\n");
    let moved = measure(dir.path(), "HEAD~1", "HEAD").expect("measured");
    assert!(moved.report.passes(), "{:?}", moved.report);
}

#[test]
fn an_answer_that_is_not_a_list_of_renames_is_an_error() {
    assert!(read_renames(b"").expect("none").is_empty());
    let one = read_renames(b"R100\0a.sh\0b.sh\0").expect("one");
    assert_eq!(one.get(&b"b.sh"[..]), Some(&b"a.sh".to_vec()));
    for bad in [&b"R100\0a.sh\0"[..], b"M\0a.sh\0b.sh\0", b"R100\0a\0b\0c\0"] {
        assert!(read_renames(bad).is_err(), "{bad:?}");
    }
}
