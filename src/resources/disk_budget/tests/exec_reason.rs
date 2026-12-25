//! The FAILED line names what could not be measured, and each rule logs what it did.

use super::super::detect;
use super::execution::{mk_target, run_env, script_for, settle_exec};
use super::*;
use std::os::unix::fs::PermissionsExt;

/// Run a pass over two idle build folders. A `find` whose first argument matches `pattern`
/// ends with `code`; every other one is real. `ROOT` stands for the rule's root.
fn pass(pattern: &str, code: u8) -> String {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dirs = [mk_target(&root, "one"), mk_target(&root, "two")];
    let root = root.to_string_lossy();
    let script = tmp.path().join("reaper.sh");
    std::fs::write(&script, script_for(&root, ReclaimKind::CargoTarget)).unwrap();
    let sys_path = std::env::var("PATH").unwrap();
    let bin = tmp.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let find = bin.join("find");
    let body = format!(
        "#!/bin/sh\nPATH='{sys_path}'\ncase \"$1\" in {}) exit {code} ;; esac\nexec find \"$@\"\n",
        pattern.replace("ROOT", &root)
    );
    std::fs::write(&find, body).unwrap();
    std::fs::set_permissions(&find, std::fs::Permissions::from_mode(0o755)).unwrap();
    settle_exec(&find);
    let path = format!("{}:{sys_path}", bin.display());
    let log = run_env(&script, &tmp.path().join("status.json"), &path, &[]);
    let left = dirs.iter().filter(|d| d.exists()).count();
    format!("{log}left={left}").replace(&*root, "ROOT")
}

#[test]
fn the_failed_line_names_what_was_not_measured() {
    for (pattern, code, reason) in [
        ("ROOT/*", 1, "idle check NOT MEASURED (find failed)"),
        ("ROOT/*", 124, "idle check NOT MEASURED (timed out)"),
        (
            "ROOT",
            124,
            "walk NOT MEASURED (find over ROOT timed out after 120s)",
        ),
        // The first of two different failures is kept.
        (
            "ROOT/one) exit 1 ;; ROOT/two",
            124,
            "idle check NOT MEASURED (find failed)",
        ),
        ("/proc/*", 124, "open-path scan NOT MEASURED (timed out)"),
        (
            "/proc/*",
            1,
            "open-path scan NOT MEASURED (saw no processes)",
        ),
    ] {
        let log = pass(pattern, code);
        assert!(
            log.contains(&format!("FAILED: {reason}, target 1%")),
            "{log}"
        );
        assert!(log.ends_with("left=2"), "{log}");
    }
}

#[test]
fn a_walk_the_pass_deadline_stopped_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dir = mk_target(&root, "one");
    let script = tmp.path().join("reaper.sh");
    let rule = script_for(&root.to_string_lossy(), ReclaimKind::CargoTarget);
    std::fs::write(&script, rule).unwrap();
    let status = tmp.path().join("status.json");
    let path = std::env::var("PATH").unwrap();
    let log = run_env(&script, &status, &path, &[("FORJAR_BUDGET_PASS_SECS", "0")]);
    let failed = "FAILED: open-path scan NOT MEASURED (pass deadline), target 1%";
    assert!(log.contains(failed) && dir.exists(), "{log}");
    // A whole pass stops at the scan, so the marker walk and the idle check are called alone.
    let funcs = format!("{}{}", detect::prelude(), detect::all_detectors());
    let body = format!(
        "fb_log() {{ echo \"$*\"; }}\n{funcs}\nFB_DEADLINE=0; FB_MARKERS=$1.m; FB_UNMLOG=$1.u\n\
         fb_find_cargo_target \"$1\"; fb_is_idle \"$1\" 1; cat \"$FB_UNMLOG\"; echo \"$FB_REASON\""
    );
    let mut sh = std::process::Command::new("sh");
    let out = sh.args(["-c", &body, "sh"]).arg(&root).output().unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    let walk = format!("find over {} not finished (pass deadline)", root.display());
    assert!(log.contains(&walk), "{log}");
    assert!(
        log.contains("idle check NOT MEASURED (pass deadline)"),
        "{log}"
    );
    assert!(!log.contains("timed out"), "{log}");
    // The ttl walk: the deadline ends between its own check and the find that answers 124.
    for (finds, what) in [("*", "scan"), ("*-mmin*", "age")] {
        let body = format!(
            "{funcs}\nN=0; fb_pass_over() {{ N=$((N + 1)); [ $N -gt 1 ]; }}; fb_in_use() {{ return 1; }}\n\
             fb_bounded() {{ case \"$*\" in {finds}) return 124 ;; esac; }}\nFB_UNMLOG=$1.{what}; fb_find_ttl_tree 1 \"$1\"; cat \"$FB_UNMLOG\""
        );
        let mut sh = std::process::Command::new("sh");
        let out = sh.args(["-c", &body, "sh"]).arg(&root).output().unwrap();
        let note = format!(
            "ttl {what} of {} not finished (pass deadline)",
            dir.display()
        );
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(&note),
            "{what}"
        );
    }
}

#[test]
fn each_rule_logs_what_it_examined_and_removed() {
    let log = pass("/no-match", 0);
    let line = log.lines().find(|l| l.contains("examined")).unwrap();
    assert!(
        line.contains("rule fixture: examined 2, removed 2 ("),
        "{log}"
    );
    assert!(
        !line.contains("(0 bytes)") && log.ends_with("left=0"),
        "{log}"
    );
    let kept = pass("ROOT/*", 1);
    assert!(kept.contains("examined 2, removed 0 (0 bytes)"), "{kept}");
}
