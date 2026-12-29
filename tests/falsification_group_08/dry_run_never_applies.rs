//! #2554: who asks `apply` only to look gets no apply and no written state.

use std::process::{Command, Stdio};

/// `(exit code, stderr, did it write)` of `forjar apply --yes` with these flags.
fn apply(flags: &str) -> (Option<i32>, String, bool) {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("a.txt");
    let config = format!(
        "version: \"1.0\"\nname: fx\nmachines:\n  local: {{hostname: localhost, addr: 127.0.0.1}}\n\
         resources:\n  a: {{type: file, machine: local, path: {}, content: x}}\n",
        target.display()
    );
    std::fs::write(dir.path().join("forjar.yaml"), config).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_forjar"));
    cmd.args(["apply", "--yes"]).args(flags.split_whitespace());
    let out = cmd.current_dir(dir.path()).stdin(Stdio::null()).output();
    let out = out.unwrap();
    let wrote =
        target.exists() || std::fs::read_dir(dir.path().join("state")).is_ok_and(|d| d.count() > 0);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.code(), err, wrote)
}

#[test]
fn a_mode_that_writes_is_refused_beside_a_look() {
    for look in [
        "--dry-run",
        "--dry-run-diff",
        "--check",
        "--diff-only",
        "--output-scripts out",
        "--dry-run --format check",
    ] {
        let (code, err, wrote) = apply(&format!("{look} --canary-machine local"));
        assert!(!wrote, "{look} applied");
        assert_eq!(code, Some(1), "{look}: {err}");
        assert!(err.contains("--canary-machine writes"), "{look}: {err}");
    }
    let (code, err, wrote) = apply("--dry-run --refresh-only");
    assert!(!wrote && code == Some(1), "{err}");
    assert!(err.contains("--refresh-only writes"), "{err}");
}

#[test]
fn a_dry_run_encrypts_nothing_and_saves_nothing() {
    let (code, err, wrote) = apply("--dry-run --encrypt-state");
    assert!(!wrote && code == Some(0), "{err}");
    assert!(!err.contains("encrypt"), "{err}");
    for save in ["--backup", "--snapshot-before s"] {
        let (code, err, wrote) = apply(&format!("--dry-run {save}"));
        assert!(!wrote && code == Some(0), "{save}: {err}");
    }
}

/// The control: without a look the canary still applies.
#[test]
fn a_canary_still_applies() {
    let (code, err, wrote) = apply("--canary-machine local");
    assert!(wrote && code == Some(0), "{err}");
}

/// Found in review: the lock went, and the run said that nothing changed.
#[test]
fn a_dry_run_removes_no_lock() {
    let said = |look: &str| apply(&format!("{look} --force-unlock no-such-lock"));
    let (code, err, _) = said("--dry-run");
    assert!(
        code == Some(0) && err.contains("no lock is removed"),
        "{err}"
    );
    // The control: the ID is looked up, and there is none.
    assert_eq!(said("").0, Some(1));
}
