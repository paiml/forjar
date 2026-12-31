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
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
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
    for bad in [
        &b"R100\0a.sh\0"[..],
        b"M\0a.sh\0b.sh\0",
        b"R100\0a\0b\0c\0",
        b"\0M\0a.sh\0b.sh\0",
        b"R100\0a.sh\0b.sh\0\0garbage\0",
        b"R100\0a.sh\0b.sh",
        b"R\0a.sh\0b.sh\0",
        b"Rxyz\0a.sh\0b.sh\0",
        b"R101\0a.sh\0b.sh\0",
    ] {
        assert!(read_renames(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn parse_ls_entry_rejects_malformed_lines() {
    for bad in [
        &b"  \ta.sh"[..],
        b"120000 blob \ta.sh",
        b"junk foo bar\ta.sh",
        b"100644 blob 0123\t",
    ] {
        assert!(parse_ls_entry(bad).is_err(), "{bad:?}");
    }
}

#[cfg(unix)]
#[test]
fn extensionless_bash_swapped_for_symlink_is_refused() {
    use std::os::unix::fs::symlink;
    let dir = repo();
    commit(dir.path(), "run", "#!/bin/bash\necho hi\n");
    std::fs::rename(dir.path().join("run"), dir.path().join("run.txt")).expect("move");
    symlink("run.txt", dir.path().join("run")).expect("link");
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "swap"]);

    let report = measure(dir.path(), "HEAD~1", "HEAD")
        .expect("measured")
        .report;
    let refused: Vec<_> = report.refused.iter().map(|r| text(&r.path)).collect();
    assert_eq!(refused, ["run// (symlink)"]);
    assert!(!report.passes());
}

#[cfg(unix)]
#[test]
fn retargeting_or_renaming_retargeted_symlink_is_refused() {
    use std::os::unix::fs::symlink;
    let dir = repo();
    std::fs::write(dir.path().join("old.txt"), "a\n").expect("write");
    std::fs::write(dir.path().join("other.txt"), "b\n").expect("write");
    symlink("old.txt", dir.path().join("old.sh")).expect("link");
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "base"]);

    // Retarget in place: old.sh -> other.txt
    std::fs::remove_file(dir.path().join("old.sh")).expect("rm");
    symlink("other.txt", dir.path().join("old.sh")).expect("relink");
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "retarget"]);
    let in_place = measure(dir.path(), "HEAD~1", "HEAD")
        .expect("measured")
        .report;
    assert!(!in_place.passes(), "{in_place:?}");

    // Rename + retarget in git (git only pairs exact symlink renames, so also
    // exercise reject_retargeted_links directly with a synthetic rename entry).
    std::fs::remove_file(dir.path().join("old.sh")).expect("rm");
    symlink("old.txt", dir.path().join("moved.sh")).expect("relink");
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "rename-retarget"]);
    let renamed = measure(dir.path(), "HEAD~1", "HEAD")
        .expect("measured")
        .report;
    assert!(!renamed.passes(), "{renamed:?}");

    let mut before = CommitState::default();
    before.links.insert(b"old.sh".to_vec(), "a".repeat(40));
    let mut after = CommitState::default();
    after.links.insert(b"moved.sh".to_vec(), "b".repeat(40));
    let mut ren = Renames::new();
    ren.insert(link(b"moved.sh"), link(b"old.sh"));
    assert!(ren.contains_key(&link(b"moved.sh")));
    reject_retargeted_links(&mut before, &after, &mut ren);
    assert!(!ren.contains_key(&link(b"moved.sh")));
}

#[cfg(unix)]
#[test]
fn cross_directory_symlink_move_is_refused() {
    use std::os::unix::fs::symlink;
    let dir = repo();
    std::fs::create_dir_all(dir.path().join("a")).expect("mkdir a");
    std::fs::write(dir.path().join("a/payload.txt"), "echo a\n").expect("write a");
    symlink("payload.txt", dir.path().join("a/old.sh")).expect("link");
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "base"]);

    std::fs::create_dir_all(dir.path().join("b")).expect("mkdir b");
    std::fs::write(dir.path().join("b/payload.txt"), "echo b\n").expect("write b");
    std::fs::rename(dir.path().join("a/old.sh"), dir.path().join("b/new.sh")).expect("mv");
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "move-across-dirs"]);

    assert!(renames(dir.path(), "HEAD~1", "HEAD")
        .expect("renames")
        .contains_key(&link(b"b/new.sh")));
    let report = measure(dir.path(), "HEAD~1", "HEAD")
        .expect("measured")
        .report;
    let refused: Vec<_> = report.refused.iter().map(|r| text(&r.path)).collect();
    assert_eq!(refused, ["b/new.sh// (symlink)"]);
    assert!(!report.passes());
}

#[cfg(unix)]
#[test]
fn renaming_symlink_onto_prior_bash_script_is_refused() {
    use std::os::unix::fs::symlink;
    let dir = repo();
    std::fs::write(dir.path().join("target.txt"), "echo hi\n").expect("write");
    symlink("target.txt", dir.path().join("existing.sh")).expect("link");
    commit(dir.path(), "run", "#!/bin/bash\necho orig\n");

    git(dir.path(), &["mv", "-f", "existing.sh", "run"]);
    git(dir.path(), &["commit", "-q", "-m", "replace-script"]);

    let report = measure(dir.path(), "HEAD~1", "HEAD")
        .expect("measured")
        .report;
    let refused: Vec<_> = report.refused.iter().map(|r| text(&r.path)).collect();
    assert_eq!(refused, ["run// (symlink)"]);
    assert!(!report.passes());
}

#[test]
fn multiple_merge_bases_fail_closed() {
    let dir = repo();
    commit(dir.path(), "base.txt", "0\n");
    git(dir.path(), &["checkout", "-q", "-b", "left"]);
    commit(dir.path(), "l1.txt", "1\n");
    git(dir.path(), &["checkout", "-q", "HEAD~1"]);
    git(dir.path(), &["checkout", "-q", "-b", "right"]);
    commit(dir.path(), "r1.txt", "1\n");
    // Criss-cross merges: left merges right, right merges left's first commit.
    git(dir.path(), &["checkout", "-q", "left"]);
    git(dir.path(), &["merge", "-q", "--no-edit", "right"]);
    git(dir.path(), &["checkout", "-q", "right"]);
    git(dir.path(), &["merge", "-q", "--no-edit", "left~1"]);

    let err = measure(dir.path(), "left", "right").expect_err("multiple merge bases");
    assert!(err.message().contains("multiple merge bases"), "{err}");
}

#[test]
fn diverging_branches_compare_from_merge_base_and_reject_flag_ref() {
    let dir = repo();
    commit(dir.path(), "a.sh", "1\n2\n");
    git(dir.path(), &["tag", "fork"]);
    git(dir.path(), &["checkout", "-q", "-b", "main-side"]);
    commit(dir.path(), "main_only.sh", "1\n2\n3\n4\n");
    git(dir.path(), &["checkout", "-q", "fork"]);
    git(dir.path(), &["checkout", "-q", "-b", "feat"]);
    commit(dir.path(), "a.sh", "1\n");

    let measured = measure(dir.path(), "main-side", "feat").expect("measured");
    assert_eq!(
        (measured.report.base_files, measured.report.base_lines),
        (1, 2)
    );
    assert_eq!(
        (measured.report.head_files, measured.report.head_lines),
        (1, 1)
    );
    assert!(measured.report.passes());

    let flag = measure(dir.path(), "--all", "feat").expect_err("flag injection");
    assert!(flag.message().contains("unknown ref"), "{flag}");
}
