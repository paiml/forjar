//! `budget_remove_dirs`: run the generated shell against real git clones.

use super::super::{apply_script, budget_of, check_script, reaper_script, state_query_script};
use super::*;
use crate::core::types::{ReclaimKind, ReclaimRule, Resource, ResourceType};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn budget(path: &str, dirs: &[&str]) -> Resource {
    let mut r = Resource {
        resource_type: ResourceType::DiskBudget,
        path: Some(path.into()),
        ..Default::default()
    };
    r.budget.remove_dirs = dirs.iter().map(|d| d.to_string()).collect();
    r.budget.reclaim = vec![ReclaimRule {
        name: "builds".into(),
        roots: vec!["/home/ci/src".into()],
        kind: ReclaimKind::CargoTarget,
        min_idle_minutes: 60,
        max_age: None,
        idle_days: None,
    }];
    r
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Whether this process can look at every other one, as root on a host can.
fn sees_every_process() -> bool {
    std::fs::read_link("/proc/1/cwd").is_ok()
}

/// A pushed, clean clone in its own temp dir, and a `bin` with stubs that go first on PATH.
struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    clone: PathBuf,
    bin: PathBuf,
    unattended: bool,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (clone, bin) = (root.join("clone"), root.join("bin"));
        std::fs::create_dir(&bin).unwrap();
        git(&root, &["init", "-q", "--bare", "origin.git"]);
        git(&root, &["clone", "-q", "origin.git", "clone"]);
        std::fs::write(clone.join("a.txt"), "a").unwrap();
        std::fs::write(clone.join(".gitignore"), "target/\n").unwrap();
        git(&clone, &["add", "."]);
        git(&clone, &["commit", "-q", "-m", "one"]);
        git(&clone, &["push", "-q", "origin", "HEAD"]);
        let f = Self {
            _tmp: tmp,
            root,
            clone,
            bin,
            unattended: false,
        };
        // The test may run as any user: play root, and "become" the owner by doing nothing.
        f.stub("id", "echo 0");
        f.stub("runuser", "shift 3; exec \"$@\"");
        f
    }

    fn stub(&self, name: &str, body: &str) {
        let p = self.bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        super::super::tests::execution::settle_exec(&p);
    }

    /// The removal half and the verdict half of the apply script, without the installer.
    fn run_on(&self, dir: &Path) -> (bool, String) {
        self.run_with(dir, &[])
    }

    fn run_with(&self, dir: &Path, env: &[(&str, &str)]) -> (bool, String) {
        let mut r = budget("/", &[dir.to_str().unwrap()]);
        r.budget.keep_dirs = self.unattended;
        let [remove, verdict] = apply_shell(&r.budget, "/");
        let path = format!("{}:{}", self.bin.display(), std::env::var("PATH").unwrap());
        let script = self.root.join("run.sh");
        let mut text = format!("set -eu\n{remove}{verdict}");
        let proc = self.root.join("proc");
        if proc.exists() {
            text = text.replace("/proc/", &format!("{}/", proc.display()));
        }
        if !sees_every_process() {
            // Not as in production: there such a process keeps the clone.
            text = text.replace("(No such file", "(Permission denied|No such file");
        }
        if proc.join("7").exists() {
            // The shell has to find itself in its /proc.
            let me = format!("{}/$$", proc.display());
            text = format!("mkdir -p {me}; ln -s / {me}/cwd\n{text}");
        }
        std::fs::write(&script, text).unwrap();
        let out = Command::new("bash")
            .stdin(std::fs::File::open(&script).unwrap())
            .env("PATH", path)
            .envs(env.iter().copied())
            .current_dir("/")
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        (
            out.status.success(),
            String::from_utf8_lossy(&text).into_owned(),
        )
    }

    fn assert_kept(&self, why: &str) {
        let (ok, text) = self.run_on(&self.clone);
        assert!(!ok && text.contains("KEEP"), "{why}: {text}");
        assert!(text.contains(why), "{why}: {text}");
        assert!(self.clone.join("a.txt").exists(), "{why}: it was removed");
    }
}

#[test]
fn a_clean_pushed_unused_clone_is_removed_and_the_inodes_are_logged() {
    let f = Fixture::new();
    std::fs::create_dir(f.clone.join("target")).unwrap();
    std::fs::write(f.clone.join("target/ignored"), "x").unwrap();
    let (ok, text) = f.run_on(&f.clone);
    assert!(ok, "{text}");
    assert!(!f.clone.exists(), "{text}");
    assert!(f.root.join("origin.git").exists());
    assert!(text.contains("inodes before") && text.contains("inodes after"));
    // A second run finds nothing to do.
    let (ok, text) = f.run_on(&f.clone);
    assert!(ok && text.contains("already gone"), "{text}");
}

#[test]
fn work_that_exists_nowhere_else_is_kept() {
    let f = Fixture::new();
    std::fs::write(f.clone.join("new.txt"), "x").unwrap();
    f.assert_kept("not committed");
    git(&f.clone, &["config", "status.showUntrackedFiles", "no"]);
    f.assert_kept("not committed");

    let f = Fixture::new();
    std::fs::write(f.clone.join("a.txt"), "b").unwrap();
    git(&f.clone, &["stash", "-q"]);
    f.assert_kept("it has a stash");

    // A commit on a branch that is not checked out.
    let f = Fixture::new();
    git(&f.clone, &["checkout", "-q", "-b", "side"]);
    git(&f.clone, &["commit", "-q", "--allow-empty", "-m", "two"]);
    git(&f.clone, &["checkout", "-q", "-"]);
    f.assert_kept("is on no remote branch");

    // A commit on no branch at all.
    let f = Fixture::new();
    git(&f.clone, &["checkout", "-q", "--detach"]);
    git(&f.clone, &["commit", "-q", "--allow-empty", "-m", "two"]);
    f.assert_kept("is on no remote branch");

    let f = Fixture::new();
    git(
        &f.clone,
        &["worktree", "add", "-q", "--detach", "../linked"],
    );
    f.assert_kept("it has linked worktrees");
}

#[test]
fn work_that_git_status_does_not_show_is_kept() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let f = Fixture::new();
        git(&f.clone, &["update-index", flag, "a.txt"]);
        std::fs::write(f.clone.join("a.txt"), "edited").unwrap();
        f.assert_kept("told not to check");
    }
    let f = Fixture::new();
    git(&f.clone, &["init", "-q", "target/inner"]);
    f.assert_kept("another clone is inside it");
}

/// git obeys GIT_DIR before `-C`: the checks must look at the named clone, not at that one.
#[test]
fn an_inherited_git_dir_does_not_redirect_the_checks() {
    let f = Fixture::new();
    git(&f.root, &["clone", "-q", "origin.git", "other"]);
    git(&f.clone, &["checkout", "-q", "-b", "side"]);
    git(&f.clone, &["commit", "-q", "--allow-empty", "-m", "two"]);
    let other = f.root.join("other/.git");
    let (ok, text) = f.run_with(&f.clone, &[("GIT_DIR", other.to_str().unwrap())]);
    assert!(!ok && text.contains("is on no remote branch"), "{text}");
    assert!(f.clone.exists());
}

#[test]
fn a_commit_that_only_a_tag_or_another_ref_holds_is_kept() {
    for name in ["refs/tags/mine", "refs/jj/keep/one"] {
        let f = Fixture::new();
        git(&f.clone, &["checkout", "-q", "--detach"]);
        git(&f.clone, &["commit", "-q", "--allow-empty", "-m", "two"]);
        git(&f.clone, &["update-ref", name, "HEAD"]);
        git(&f.clone, &["checkout", "-q", "-"]);
        f.assert_kept("is on no remote branch");
    }
}

#[test]
fn a_bare_clone_inside_is_kept() {
    // A repository is what holds HEAD, objects and refs, whatever its name.
    for inner in ["target/inner.git", "target/my backup", ".git/copy"] {
        let f = Fixture::new();
        git(&f.clone, &["init", "-q", "--bare", inner]);
        f.assert_kept("another clone is inside it");
    }
    let f = Fixture::new();
    std::fs::create_dir_all(f.clone.join("target/objects")).unwrap();
    std::fs::create_dir_all(f.clone.join("target/refs")).unwrap();
    let (ok, text) = f.run_on(&f.clone);
    assert!(
        ok && !f.clone.exists(),
        "a build folder is no repository: {text}"
    );
}

#[test]
fn an_edit_a_staged_file_and_an_untracked_file_are_each_kept() {
    let f = Fixture::new();
    std::fs::write(f.clone.join("a.txt"), "edited").unwrap();
    f.assert_kept("not committed");
    git(&f.clone, &["checkout", "-q", "a.txt"]);
    std::fs::write(f.clone.join("b.txt"), "b").unwrap();
    f.assert_kept("not committed");
    git(&f.clone, &["add", "b.txt"]);
    f.assert_kept("not committed");
}

#[test]
fn a_plain_folder_a_linked_worktree_and_a_submodule_are_kept() {
    let f = Fixture::new();
    let (plain, linked) = (f.root.join("plain"), f.root.join("linked"));
    std::fs::create_dir(&plain).unwrap();
    std::fs::write(plain.join("only-copy"), "x").unwrap();
    git(
        &f.clone,
        &["worktree", "add", "-q", "--detach", "../linked"],
    );
    for dir in [&plain, &linked] {
        let (ok, text) = f.run_on(dir);
        assert!(!ok && text.contains("not a git clone of its own"), "{text}");
        assert!(dir.exists());
    }
    let f = Fixture::new();
    std::fs::create_dir_all(f.clone.join(".git/modules/sub")).unwrap();
    f.assert_kept("it has submodules");
}

/// A link in the middle of the path, and a link in the clone that points out of it.
#[test]
fn a_symlink_never_leads_the_removal_out_of_the_named_directory() {
    let f = Fixture::new();
    let outside = f.root.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("keep"), "x").unwrap();
    symlink(&f.root, f.root.join("way")).unwrap();
    let (ok, text) = f.run_on(&f.root.join("way/clone"));
    assert!(!ok && text.contains("symbolic link"), "{text}");
    symlink(&outside, f.clone.join("out")).unwrap();
    git(&f.clone, &["add", "out"]);
    git(&f.clone, &["commit", "-q", "-m", "link"]);
    git(&f.clone, &["push", "-q", "origin", "HEAD"]);
    let (ok, text) = f.run_on(&f.clone);
    assert!(ok && !f.clone.exists(), "{text}");
    assert!(outside.join("keep").exists(), "rm followed the link");
}

#[test]
fn a_directory_in_use_is_kept() {
    let f = Fixture::new();
    let mut inside = Command::new("sleep")
        .arg("60")
        .current_dir(&f.clone)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    super::super::tests::execution::wait_until_inside(&inside, &f.clone);
    f.assert_kept("in use");
    inside.kill().unwrap();
    inside.wait().unwrap();
    // Only named in the arguments of a process.
    let mut named = Command::new("sh")
        .args(["-c", "read x", "sh"])
        .arg(f.clone.join("a.txt"))
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    f.assert_kept("in use");
    named.kill().unwrap();
    named.wait().unwrap();
    assert!(f.run_on(&f.clone).0);
}

#[test]
fn what_cannot_be_measured_is_kept() {
    let f = Fixture::new();
    f.stub("timeout", "exit 124");
    f.assert_kept("git cannot read it");
    // Only the look at /proc runs out of time.
    f.stub(
        "timeout",
        "shift; case \"$1\" in find|grep) exit 124 ;; esac; exec \"$@\"",
    );
    f.assert_kept("did not finish");
    std::fs::remove_file(f.bin.join("timeout")).unwrap();
    f.stub("id", "echo 1000");
    f.assert_kept("only root can see every process");
}

#[test]
fn a_directory_that_is_not_its_own_clone_is_kept() {
    let f = Fixture::new();
    let sub = f.clone.join("sub");
    std::fs::create_dir(&sub).unwrap();
    let (ok, text) = f.run_on(&sub);
    assert!(!ok && text.contains("not a git clone of its own"), "{text}");
    let link = f.root.join("link");
    symlink(&f.clone, &link).unwrap();
    let (ok, text) = f.run_on(&link);
    assert!(!ok && text.contains("symbolic link"), "{text}");
    assert!(sub.exists() && link.exists());
}

#[test]
fn only_a_plain_deep_path_below_the_budget_is_accepted() {
    let refused = [
        ("/mnt/raid", "raid"),
        ("/mnt/raid", "/mnt/raid/a/../b"),
        ("/mnt/raid", "/mnt/raid//a"),
        ("/mnt/raid", "/mnt/raid/a/"),
        ("/mnt/raid", "/mnt/raid/*"),
        ("/mnt/raid", "/mnt/raid/a b"),
        ("/mnt/raid", "/mnt/raid/$(id)"),
        ("/mnt/raid", "/mnt/raid2/a"),
        ("/mnt/raid", "/mnt/raid"),
        ("/", "/home/ci"),
        ("/", "/"),
    ];
    for (path, dir) in refused {
        assert!(budget_of(&budget(path, &[dir])).is_err(), "{path} {dir}");
    }
    for (path, dir) in [("/mnt/raid", "/mnt/raid/w70-c05"), ("/", "/tmp/cic-dm")] {
        budget_of(&budget(path, &[dir])).unwrap();
    }
}

#[test]
fn apply_removes_check_reports_and_the_timer_never_knows() {
    let dir = "/mnt/raid/w70-c05";
    let (with, without) = (budget("/mnt/raid", &[dir]), budget("/mnt/raid", &[]));
    assert_eq!(reaper_script(&with), reaper_script(&without));
    let apply = apply_script(&with);
    crate::transport::validate_i8(&apply).unwrap_or_else(|(e, _)| panic!("{e}"));
    let removal = apply.find("fd_remove '/mnt/raid/w70-c05'").unwrap();
    assert!(removal < apply.find("mkdir -p /usr/local/sbin").unwrap());
    assert!(!apply_script(&without).contains("fd_"));
    assert!(check_script(&with).contains("unremoved"));
    assert!(state_query_script(&with).contains("disk_budget_unremoved_dirs"));
    assert!(!state_query_script(&without).contains("unremoved"));
    for script in [check_script(&with), state_query_script(&with)] {
        crate::transport::validate_i8(&script).unwrap_or_else(|(e, _)| panic!("{e}"));
    }
}

#[path = "named_review_tests.rs"]
mod review;
