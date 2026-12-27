//! `forjar disk comply` on this computer, with a config that asks little, much or nothing (#1556).

use std::process::{Command, Stdio};

/// Exit code and output with these budgets and this TMPDIR.
fn comply(budgets: &str, tmpdir: Option<&str>, args: &[&str]) -> (Option<i32>, String) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("forjar.yaml");
    let machines = "  m1: {hostname: a, addr: 127.0.0.1}\n  m2: {hostname: b, addr: 10.0.0.2}\n";
    let config = format!("version: \"1.0\"\nname: fx\nmachines:\n{machines}resources:{budgets}\n");
    std::fs::write(&file, config).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_forjar"));
    cmd.args(["disk", "comply", "-f"]).arg(&file).args(args);
    cmd.env_remove("TMPDIR").stdin(Stdio::null());
    if let Some(tmp) = tmpdir {
        cmd.env("TMPDIR", tmp);
    }
    let out = cmd.output().unwrap();
    (out.status.code(), String::from_utf8(out.stdout).unwrap())
}

/// A budget on `machine` with this floor, and one `kind` rule on `roots`.
fn budget(machine: &str, floor: u64, kind: &str, roots: &str) -> String {
    let age = if kind == "ttl_tree" {
        ", max_age: 7d"
    } else {
        ""
    };
    format!(
        "\n  disk-{machine}:\n    type: disk_budget\n    machine: {machine}\n    path: /tmp\n    \
         budget_critical_free_gb: {floor}\n    budget_reclaim:\n      \
         - {{name: r, kind: {kind}, roots: [{roots}], min_idle_minutes: 60{age}}}"
    )
}

const ROOTS: &str = "/tmp, /var/tmp";

#[test]
fn room_a_tmpdir_and_a_cleanup_rule_pass_and_each_of_them_is_needed() {
    let good = budget("m1", 0, "ttl_tree", ROOTS);
    let (code, out) = comply(&good, Some("/tmp"), &[]);
    assert_eq!(code, Some(0), "{out}");

    let full = budget("m1", 1 << 40, "ttl_tree", ROOTS);
    let (code, out) = comply(&full, Some("/tmp"), &[]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("FAIL free-space"), "{out}");

    for tmpdir in [None, Some("/no/such/dir"), Some("tmp")] {
        let (code, out) = comply(&good, tmpdir, &[]);
        assert_eq!(code, Some(1), "{tmpdir:?}: {out}");
        assert!(out.contains("FAIL tmpdir"), "{out}");
    }
    for (kind, roots) in [
        ("ttl_tree", "/var/tmp"),
        ("cargo_target", ROOTS),
        ("ttl_tree", "/var/tmp, /tmp/one"),
    ] {
        let (code, out) = comply(&budget("m1", 0, kind, roots), Some("/tmp"), &[]);
        assert_eq!(code, Some(1), "{kind} {roots}: {out}");
        assert!(out.contains("/tmp: no ttl_tree rule"), "{out}");
    }
}

#[test]
fn a_floor_that_is_not_known_is_no_verdict() {
    let two = budget("m1", 0, "ttl_tree", ROOTS) + &budget("m2", 1 << 40, "ttl_tree", ROOTS);
    assert_eq!(comply(&two, Some("/tmp"), &[]).0, Some(2));
    assert_eq!(comply(&two, Some("/tmp"), &["-m", "m1"]).0, Some(0));
    assert_eq!(comply(&two, Some("/tmp"), &["-m", "m2"]).0, Some(1));
    assert_eq!(comply(&two, Some("/tmp"), &["-m", "m3"]).0, Some(2));

    let gone = budget("m1", 0, "ttl_tree", ROOTS).replace("path: /tmp", "path: /no/such/disk");
    let (code, out) = comply(&gone, Some("/tmp"), &[]);
    assert_eq!(code, Some(2), "{out}");
    assert!(out.contains("NO_VERDICT free-space"), "{out}");
    let (_, out) = comply(" {}", Some("/tmp"), &[]);
    assert!(out.contains("NO_VERDICT free-space"), "{out}");
}
