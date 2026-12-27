//! `budget_remove_dirs`: the cases of the review of #2477 (points 1 to 9 but 8), and of #2479.

use super::*;

/// A /proc of the test's own, for mount tables that would need root: this shell's table, with the
/// clone's filesystem as device 8:1, and the table of process 7.
fn fake_proc(f: &Fixture, line_of_7: &str) {
    let out = Command::new("stat")
        .args(["-c", "%m"])
        .arg(&f.clone)
        .output();
    let top = String::from_utf8(out.unwrap().stdout).unwrap();
    let (top, clone) = (top.trim(), f.clone.to_str().unwrap());
    let source = clone.strip_prefix(top.trim_end_matches('/')).unwrap();
    let own = format!("22 1 8:1 / {top} rw - ext4 /dev/x rw\n");
    let line = line_of_7
        .replace("SOURCE", source)
        .replace("PARENT", source.strip_suffix("/clone").unwrap())
        .replace("CLONE", clone);
    for (pid, text) in [("self", own.clone()), ("7", format!("{own}{line}\n"))] {
        let dir = f.root.join("proc").join(pid);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mountinfo"), text).unwrap();
    }
}

/// Review of #2477, 1, 3 and 9: `rm` empties the source of a bind mount inside the clone, and a
/// container uses the clone under another path.
#[test]
fn a_clone_that_a_mount_table_names_is_kept() {
    for line in [
        "83 57 8:1 /data/modules CLONE/target rw - ext4 /dev/x rw",
        "83 57 0:9 / CLONE rw - tmpfs tmpfs rw",
        "83 57 8:1 SOURCE /work rw - ext4 /dev/x rw",
        "83 57 8:1 SOURCE/target /work rw - ext4 /dev/x rw",
    ] {
        let f = Fixture::new();
        fake_proc(&f, line);
        f.assert_kept("mounted elsewhere, or a mount is on it or inside");
    }
    // The same path on another filesystem, and a neighbour with a longer name.
    for line in [
        "83 57 8:2 SOURCE /work rw - ext4 /dev/y rw",
        "83 57 8:1 SOURCE2 /work rw - ext4 /dev/x rw",
    ] {
        let f = Fixture::new();
        fake_proc(&f, line);
        let (ok, text) = f.run_on(&f.clone);
        assert!(ok && !f.clone.exists(), "{line}: {text}");
    }
}

/// Review of #2479, 2: `stat %m` walks past a bind mount from the same filesystem, so the place of
/// the clone in the filesystem has to come from the mount table.
#[test]
fn a_clone_below_a_bind_mount_is_still_found_in_the_mount_tables() {
    for (ws, work, kept) in [
        ("my\\040ws", "clone", true),
        ("ws", "clone", true),
        ("ws", "other", false),
    ] {
        let f = Fixture::new();
        fake_proc(&f, "");
        let bind = format!(
            "40 22 8:1 /data/{ws} {} rw - ext4 /dev/x rw\n",
            f.root.display()
        );
        for (pid, more) in [
            ("self", String::new()),
            (
                "7",
                format!("83 57 8:1 /data/{ws}/{work} /work rw - ext4 /dev/x rw\n"),
            ),
        ] {
            let table = f.root.join("proc").join(pid).join("mountinfo");
            let own = std::fs::read_to_string(&table).unwrap();
            std::fs::write(&table, format!("{own}{bind}{more}")).unwrap();
        }
        if kept {
            f.assert_kept("mounted elsewhere, or a mount is on it or inside");
        } else {
            let (ok, text) = f.run_on(&f.clone);
            assert!(ok && !f.clone.exists(), "{text}");
        }
    }
}

/// Review of #2479, 3: a tool that fails is not a tool that found nothing.
#[test]
fn a_tool_that_fails_keeps_the_clone() {
    let real = "PATH=${PATH#*:}; exec";
    for pattern in ["a-zS", "160000"] {
        let f = Fixture::new();
        f.stub(
            "grep",
            &format!("case \"$*\" in *{pattern}*) exit 2;; esac\n{real} grep \"$@\""),
        );
        f.assert_kept("grep failed");
    }
    let f = Fixture::new();
    fake_proc(&f, "83 57 8:1 PARENT /builds rw - ext4 /dev/x rw");
    symlink("/builds/clone/src", f.root.join("proc/7/cwd")).unwrap();
    f.stub("sed", "exit 1");
    f.assert_kept("the mount tables cannot be read");
    // A table that is there and cannot be read.
    let f = Fixture::new();
    fake_proc(&f, "");
    std::fs::create_dir_all(f.root.join("proc/8/mountinfo")).unwrap();
    f.assert_kept("the mount tables cannot be read");
    let f = Fixture::new();
    fake_proc(&f, "");
    std::fs::create_dir_all(f.root.join("proc/8/maps")).unwrap();
    f.assert_kept("the look at /proc did not finish");
}

/// Review of #2479, 4: a repository in .git is a repository; a branch called `x.git` is none.
#[test]
fn a_clone_inside_the_git_folder_is_kept() {
    for inner in [".git/inner", ".git/refs/inner"] {
        let f = Fixture::new();
        git(&f.clone, &["init", "-q", inner]);
        f.assert_kept("another clone is inside it");
    }
    let f = Fixture::new();
    git(&f.clone, &["branch", "x.git"]);
    let (ok, text) = f.run_on(&f.clone);
    assert!(ok && !f.clone.exists(), "{text}");
}

/// A container that has the folder above the clone: only a process in the clone keeps it.
#[test]
fn a_process_that_sees_the_clone_under_another_path_keeps_it() {
    for (cwd, kept) in [("/builds/clone/src", true), ("/builds/other", false)] {
        let f = Fixture::new();
        fake_proc(&f, "83 57 8:1 PARENT /builds rw - ext4 /dev/x rw");
        symlink(cwd, f.root.join("proc/7/cwd")).unwrap();
        if kept {
            f.assert_kept("in use");
        } else {
            let (ok, text) = f.run_on(&f.clone);
            assert!(ok && !f.clone.exists(), "{text}");
        }
    }
}

/// Review of #2477, 5: a /proc that shows nothing is not a machine without processes.
#[test]
fn a_proc_that_cannot_be_read_keeps_the_clone() {
    let f = Fixture::new();
    std::fs::create_dir(f.root.join("proc")).unwrap();
    f.assert_kept("/proc cannot be read");
    fake_proc(&f, "");
    std::fs::remove_file(f.root.join("proc/self/mountinfo")).unwrap();
    f.assert_kept("the mount tables cannot be read");
}

/// Review of #2477, 14: an unattended run keeps what `apply` would remove, and wants the same state.
#[test]
fn an_unattended_run_keeps_a_clean_clone() {
    let mut r = budget("/", &["/srv/ws/clone"]);
    let attended = crate::core::planner::hash_desired_state(&r);
    r.budget.keep_dirs = true;
    assert_eq!(attended, crate::core::planner::hash_desired_state(&r));
    let mut f = Fixture::new();
    f.unattended = true;
    f.assert_kept("run forjar apply to remove it");
    let (ok, text) = f.run_on(&f.root.join("gone"));
    assert!(ok, "a directory that is gone is no reason to fail: {text}");
}

/// Review of #2477, 2: the edit is only in .git/rebase-merge/autostash.
#[test]
fn a_paused_git_operation_keeps_the_clone() {
    let f = Fixture::new();
    std::fs::write(f.clone.join("b.txt"), "b").unwrap();
    git(&f.clone, &["add", "."]);
    git(&f.clone, &["commit", "-q", "-m", "two"]);
    git(&f.clone, &["push", "-q", "origin", "HEAD"]);
    std::fs::write(f.clone.join("a.txt"), "edited").unwrap();
    let edit = "sequence.editor=sed -i 1s/^pick/edit/";
    git(
        &f.clone,
        &["-c", edit, "rebase", "-q", "-i", "--autostash", "HEAD~1"],
    );
    let now = std::fs::read_to_string(f.clone.join("a.txt")).unwrap();
    assert_eq!(now, "a", "the edit must be in the autostash");
    f.assert_kept("a git operation is not finished: rebase-merge");
    for op in [
        "MERGE_AUTOSTASH",
        "rebase-apply",
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "BISECT_LOG",
        "sequencer",
    ] {
        let f = Fixture::new();
        std::fs::write(f.clone.join(".git").join(op), "").unwrap();
        f.assert_kept("a git operation is not finished");
    }
}

/// Review of #2477, 4.
#[test]
fn a_commit_that_only_a_note_or_the_reflog_holds_is_kept() {
    let f = Fixture::new();
    git(&f.clone, &["notes", "add", "-m", "note"]);
    f.assert_kept("is on no remote branch");
    let f = Fixture::new();
    git(&f.clone, &["commit", "-q", "--allow-empty", "-m", "two"]);
    git(&f.clone, &["reset", "-q", "--hard", "HEAD~1"]);
    f.assert_kept("only the reflog holds commit");
    git(&f.clone, &["reflog", "expire", "--expire=now", "--all"]);
    let (ok, text) = f.run_on(&f.clone);
    assert!(ok && !f.clone.exists(), "{text}");
}

/// Review of #2477, 6: status does not list what lies in the folder of a submodule.
#[test]
fn files_in_the_folder_of_a_submodule_that_was_never_set_up_are_kept() {
    let f = Fixture::new();
    let link = "160000,1234567890123456789012345678901234567890,sub";
    git(&f.clone, &["update-index", "--add", "--cacheinfo", link]);
    git(&f.clone, &["commit", "-q", "-m", "sub"]);
    git(&f.clone, &["push", "-q", "origin", "HEAD"]);
    std::fs::create_dir(f.clone.join("sub")).unwrap();
    std::fs::write(f.clone.join("sub/only-copy"), "x").unwrap();
    f.assert_kept("it has submodules");
}

/// Review of #2477, 7: a hook that says "nothing changed" hides an edit from status.
#[test]
fn a_stale_fsmonitor_hook_does_not_hide_an_edit() {
    let f = Fixture::new();
    f.stub("quiet-hook", "printf 'token\\0'");
    let hook = f.bin.join("quiet-hook");
    git(
        &f.clone,
        &["config", "core.fsmonitor", hook.to_str().unwrap()],
    );
    git(&f.clone, &["update-index", "--fsmonitor"]);
    git(&f.clone, &["status"]);
    std::fs::write(f.clone.join("a.txt"), "edited").unwrap();
    f.assert_kept("not committed");
}
