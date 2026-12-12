//! FS-0992 round 2: bounded walks, the pass deadline and fail-closed finders.
//! Split out of execution.rs to keep each file under the 500-line cap.

use super::execution::{mk_target, run_env, script_for};
use super::*;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

/// FS-0992: a pass whose deadline has already passed deletes nothing and says so.
/// The `df` stub makes the target reachable, so without the deadline the dead
/// sibling WOULD be removed and this test fails.
#[test]
fn a_pass_past_its_deadline_deletes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let dead = mk_target(&root, "dead");
    let script = tmp.path().join("reaper.sh");
    std::fs::write(
        &script,
        script_for(&root.to_string_lossy(), ReclaimKind::CargoTarget),
    )
    .unwrap();
    let status = tmp.path().join("status.json");
    let log = run_env(
        &script,
        &status,
        &std::env::var("PATH").unwrap(),
        &[("FORJAR_BUDGET_PASS_SECS", "0")],
    );
    assert!(log.contains("NOT MEASURED"), "{log}");
    assert!(
        dead.exists(),
        "a pass past its deadline must delete nothing: {log}"
    );
}

/// FS-0992 item 3: a leading-zero pass budget (`08`) is refused with a message and the
/// default is used. Before the fix, sh read `08` as octal and aborted the deadline
/// arithmetic, so the pass never reached its `complete:` line.
#[test]
fn a_leading_zero_pass_budget_is_refused_with_a_message() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    mk_target(&root, "dead");
    let script = tmp.path().join("reaper.sh");
    std::fs::write(
        &script,
        script_for(&root.to_string_lossy(), ReclaimKind::CargoTarget),
    )
    .unwrap();
    let status = tmp.path().join("status.json");
    let log = run_env(
        &script,
        &status,
        &std::env::var("PATH").unwrap(),
        &[("FORJAR_BUDGET_PASS_SECS", "08")],
    );
    assert!(
        log.contains("FORJAR_BUDGET_PASS_SECS refused: '08'"),
        "a leading-zero budget must print the refusal: {log}"
    );
    assert!(
        !log.contains("arithmetic") && !log.contains("Illegal number"),
        "the refusal must not be a shell arithmetic error: {log}"
    );
    assert!(
        log.contains("complete:"),
        "the pass must still run to its end: {log}"
    );
}

/// Body of a `git` shim that answers like a clean, fully pushed worktree.
pub(super) const FAST_GIT: &str = "case \"$3\" in\nrev-parse) case \"$4\" in --git-dir) echo .git ;; *) echo origin/main ;; esac ;;\nrev-list) echo 0 ;;\nesac\nexit 0";

/// Write an executable `name` shim with `body` into a new dir under `base`.
pub(super) fn write_shim(
    base: &std::path::Path,
    dir: &str,
    name: &str,
    body: &str,
) -> std::path::PathBuf {
    let d = base.join(dir);
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    d
}

/// Age a path two days, past the one-minute idle floor.
fn age_two_days(p: &std::path::Path) {
    let st = Command::new("touch")
        .args(["-d", "2 days ago"])
        .arg(p)
        .status()
        .unwrap();
    assert!(st.success());
}

/// A dead git worktree: `.git` is a FILE (the linked-worktree form), aged 2 days.
fn mk_worktree(root: &std::path::Path, name: &str) -> std::path::PathBuf {
    let d = root.join(name);
    std::fs::create_dir_all(&d).unwrap();
    let g = d.join(".git");
    std::fs::write(&g, "gitdir: /nonexistent/.git/worktrees/dead\n").unwrap();
    age_two_days(&g);
    age_two_days(&d);
    d
}

pub(super) fn status_json(p: &std::path::Path) -> serde_json::Value {
    let text = std::fs::read_to_string(p)
        .unwrap_or_else(|e| panic!("no heartbeat at {}: {e}", p.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("heartbeat is not valid JSON ({e}): {text}"))
}

/// FS-0992 item 1: a git call that outlives the pass deadline is killed. The walk
/// reports NOT MEASURED and the dead worktree stays. The marker is written only
/// if the slow git runs to completion, so its absence proves the kill.
#[test]
fn a_git_call_past_the_pass_deadline_is_killed_and_nothing_is_deleted() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("wt");
    let dead = mk_worktree(&root, "dead");
    let script = tmp.path().join("reaper.sh");
    std::fs::write(
        &script,
        script_for(&root.to_string_lossy(), ReclaimKind::AbandonedWorktree),
    )
    .unwrap();
    let mark = tmp.path().join("slow-git-finished");
    let slow = write_shim(
        tmp.path(),
        "slowgit",
        "git",
        &format!("sleep 15\ntouch '{}'\nexit 0", mark.display()),
    );
    let path = format!("{}:{}", slow.display(), std::env::var("PATH").unwrap());
    let log = run_env(
        &script,
        &tmp.path().join("status.json"),
        &path,
        &[("FORJAR_BUDGET_PASS_SECS", "2")],
    );
    assert!(
        !mark.exists(),
        "the slow git ran to completion instead of being killed at the deadline: {log}"
    );
    assert!(log.contains("NOT MEASURED"), "{log}");
    assert!(
        dead.exists(),
        "a walk past its deadline must delete nothing: {log}"
    );
}

/// Positive control for the test above: the same fixture with a fast git and the
/// default deadline reclaims the dead worktree, so the fixture really is dead.
#[test]
fn the_same_dead_worktree_with_a_fast_git_is_reclaimed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("wt");
    let dead = mk_worktree(&root, "dead");
    let script = tmp.path().join("reaper.sh");
    std::fs::write(
        &script,
        script_for(&root.to_string_lossy(), ReclaimKind::AbandonedWorktree),
    )
    .unwrap();
    let fast = write_shim(tmp.path(), "fastgit", "git", FAST_GIT);
    let path = format!("{}:{}", fast.display(), std::env::var("PATH").unwrap());
    let log = run_env(&script, &tmp.path().join("status.json"), &path, &[]);
    assert!(
        !dead.exists(),
        "the fixture must be reclaimable when git answers in time: {log}"
    );
}

/// FS-0992 item 2: with no timeout(1) on PATH every bounded command fails closed.
/// No walk runs and nothing is deleted, and the log names the missing binary. A
/// fast git shim keeps the walk itself runnable, so only the missing timeout can
/// stop it.
#[test]
fn without_timeout_on_path_no_walk_runs_and_nothing_is_deleted() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("wt");
    let dead = mk_worktree(&root, "dead");
    let script = tmp.path().join("reaper.sh");
    std::fs::write(
        &script,
        script_for(&root.to_string_lossy(), ReclaimKind::AbandonedWorktree),
    )
    .unwrap();
    let fast = write_shim(tmp.path(), "fastgit", "git", FAST_GIT);
    // A PATH that holds every system binary except timeout.
    let bare = tmp.path().join("bare-bin");
    std::fs::create_dir_all(&bare).unwrap();
    for sys in ["/usr/bin", "/bin"] {
        let Ok(entries) = std::fs::read_dir(sys) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            let dst = bare.join(&name);
            if name != "timeout" && dst.symlink_metadata().is_err() {
                std::os::unix::fs::symlink(e.path(), &dst).unwrap();
            }
        }
    }
    assert!(
        !bare.join("timeout").exists(),
        "precondition: no timeout on the farm PATH"
    );
    let path = format!("{}:{}", fast.display(), bare.display());
    let log = run_env(&script, &tmp.path().join("status.json"), &path, &[]);
    assert!(
        dead.exists(),
        "with no timeout(1) no bounded walk may run, so nothing may be deleted: {log}"
    );
    assert!(
        log.contains("timeout"),
        "the log must name the missing timeout(1): {log}"
    );
}

/// FS-0992 item 3: FORJAR_BUDGET_FIND_TIMEOUT=0 means "no limit" to GNU timeout.
/// A zero, empty or non-digit value is refused to the default, and the refusal is
/// printed. A recording timeout shim captures the value each bounded call uses.
#[test]
fn a_find_timeout_below_one_is_refused_to_the_default() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    mk_target(&root, "dead");
    let script = tmp.path().join("reaper.sh");
    std::fs::write(
        &script,
        script_for(&root.to_string_lossy(), ReclaimKind::CargoTarget),
    )
    .unwrap();
    let used = tmp.path().join("timeout-values");
    let rec = write_shim(
        tmp.path(),
        "rectimeout",
        "timeout",
        &format!("echo \"$3\" >>'{}'\nshift 3\nexec \"$@\"", used.display()),
    );
    let sys = std::env::var("PATH").unwrap();
    for bad in ["0", "", "abc"] {
        let _ = std::fs::remove_file(&used);
        let log = run_env(
            &script,
            &tmp.path().join("status.json"),
            &format!("{}:{sys}", rec.display()),
            &[("FORJAR_BUDGET_FIND_TIMEOUT", bad)],
        );
        let values = std::fs::read_to_string(&used).unwrap_or_default();
        assert!(
            !values.trim().is_empty(),
            "{bad:?}: no bounded command ran, so the check proves nothing: {log}"
        );
        for v in values.lines() {
            assert!(
                v.parse::<u64>().is_ok_and(|n| n >= 1),
                "{bad:?}: timeout got {v:?}, not a value >= 1: {log}"
            );
        }
        assert!(
            log.contains("FORJAR_BUDGET_FIND_TIMEOUT"),
            "{bad:?}: the refusal must be printed: {log}"
        );
    }
}
/// A dead target whose only file is 20 days old: a TTL candidate, not a media tree.
fn mk_old_tree(root: &std::path::Path, name: &str) -> std::path::PathBuf {
    let d = root.join(name);
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("notes.txt");
    std::fs::write(&f, "x").unwrap();
    for p in [&f, &d] {
        let st = Command::new("touch")
            .args(["-d", "20 days ago"])
            .arg(p)
            .status()
            .unwrap();
        assert!(st.success());
    }
    d
}

/// FS-0992 items 1 and 7: every finder returns by the pass deadline with NOT
/// MEASURED and deletes nothing. `find` and `git` shims sleep 15 s and then mark
/// their own completion, so the marker's absence proves each call was killed.
/// Glob and claude-scratchpad run no external command, so for them the deadline
/// is already past when the finder would start (no shim, pass 0).
#[test]
fn every_finder_returns_by_the_pass_deadline_with_not_measured_and_deletes_nothing() {
    let sys = std::env::var("PATH").unwrap();
    for kind in [
        ReclaimKind::CargoTarget,
        ReclaimKind::AbandonedWorktree,
        ReclaimKind::TtlTree,
        ReclaimKind::Glob,
        ReclaimKind::ClaudeScratchpad,
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("src");
        let dead = match kind {
            ReclaimKind::AbandonedWorktree => mk_worktree(&root, "dead"),
            ReclaimKind::TtlTree => mk_old_tree(&root, "dead"),
            _ => mk_target(&root, "dead"),
        };
        let root_arg = match kind {
            ReclaimKind::Glob => format!("{}/*", root.display()),
            _ => root.to_string_lossy().into_owned(),
        };
        let script = tmp.path().join("reaper.sh");
        std::fs::write(&script, script_for(&root_arg, kind)).unwrap();
        let mark = tmp.path().join("finished");
        let external = !matches!(kind, ReclaimKind::Glob | ReclaimKind::ClaudeScratchpad);
        let (pass, path) = if external {
            let body = format!("sleep 15\ntouch '{}'\nexit 0", mark.display());
            // The worktree finder gets a slow git ONLY. A slow find would be cut off
            // first and mask a git call that is not bounded (the item 7 gap).
            if !matches!(kind, ReclaimKind::AbandonedWorktree) {
                write_shim(tmp.path(), "slow", "find", &body);
            }
            let dir = write_shim(tmp.path(), "slow", "git", &body);
            ("2", format!("{}:{sys}", dir.display()))
        } else {
            ("0", sys.clone())
        };
        let started = std::time::Instant::now();
        let log = run_env(
            &script,
            &tmp.path().join("status.json"),
            &path,
            &[("FORJAR_BUDGET_PASS_SECS", pass)],
        );
        let took = started.elapsed();
        assert!(
            took < std::time::Duration::from_secs(10),
            "{kind:?}: the walk ran {took:?}, past a 2 s pass deadline: {log}"
        );
        assert!(
            !mark.exists(),
            "{kind:?}: a slow command ran to completion instead of being killed: {log}"
        );
        assert!(log.contains("NOT MEASURED"), "{kind:?}: {log}");
        assert!(
            dead.exists(),
            "{kind:?}: a walk past its deadline must delete nothing: {log}"
        );
    }
}

/// FS-0992 fail-closed: a `find` that fails outright (not a timeout) proves nothing
/// about idleness, so the candidate is kept. A find shim that exits 1 with no
/// output must not read as "idle" and remove a live directory.
#[test]
fn a_failing_idle_check_keeps_the_candidate() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dead = mk_target(&root, "dead");
    let script = tmp.path().join("reaper.sh");
    // The cargo-target finder consults fb_is_idle; the glob finder does not.
    std::fs::write(
        &script,
        script_for(&root.to_string_lossy(), ReclaimKind::CargoTarget),
    )
    .unwrap();
    // Only the idle probe (`-mmin`) fails; enumeration still works, so the candidate
    // is listed and the idle check alone decides whether it is removed.
    let sys = std::env::var("PATH").unwrap();
    let real_find = std::env::split_paths(&sys)
        .map(|d| d.join("find"))
        .find(|p| p.is_file())
        .expect("find on PATH");
    let shim = format!(
        "case \"$*\" in *-mmin*) exit 1 ;; esac\nexec '{}' \"$@\"",
        real_find.display()
    );
    let broken = write_shim(tmp.path(), "broken", "find", &shim);
    let path = format!("{}:{sys}", broken.display());
    let log = run_env(&script, &tmp.path().join("status.json"), &path, &[]);
    assert!(
        dead.exists(),
        "a failed idle check must keep the candidate: {log}"
    );
}

/// FS-0992 item 2, on the helper itself. The generated reaper stops at its own
/// guard before any rule runs, so the `fb_bounded` fallback is reached only by this
/// direct call: with no timeout(1) on PATH the command must not run at all.
#[test]
fn fb_bounded_without_timeout_never_runs_its_command() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let sys = std::env::var("PATH").unwrap();
    // Only what fb_bounded needs. timeout(1) is deliberately not linked.
    for tool in ["sh", "nice", "touch", "awk"] {
        let real = std::env::split_paths(&sys)
            .map(|d| d.join(tool))
            .find(|p| p.is_file())
            .unwrap_or_else(|| panic!("{tool} on PATH"));
        std::os::unix::fs::symlink(&real, bin.join(tool)).unwrap();
    }
    let marker = tmp.path().join("ran");
    let script = tmp.path().join("bounded.sh");
    let body = format!(
        "fb_now() {{ awk '{{ print int($1) }}' /proc/uptime; }}\n\
         FB_DEADLINE=$(( $(fb_now) + 600 ))\n\
         {}\n\
         fb_bounded touch '{}'\n\
         echo \"rc=$?\"\n",
        crate::resources::disk_budget::detect::prelude(),
        marker.display()
    );
    std::fs::write(&script, body).unwrap();
    let out = Command::new(bin.join("sh"))
        .arg(&script)
        .env_clear()
        .env("PATH", &bin)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("rc=124"),
        "fb_bounded must answer 124: {stdout}"
    );
    assert!(
        !marker.exists(),
        "no timeout(1): the walk must not run unbounded"
    );
}
