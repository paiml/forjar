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
