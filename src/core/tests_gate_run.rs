//! Fail-closed cases for reading a gate verdict. Each planted fault must read
//! UNMEASURED (exit 2); only a well-formed agreeing verdict may PASS.

use super::gate_run::{read_verdict, Outcome, Verdict};

const PASS: &str = "GATE g PASS predicate=p left=1 op=le right=8000";
const FAIL: &str = "GATE g FAIL predicate=p left=9000 op=le right=8000";
const UNM: &str = "GATE g UNMEASURED reason=step-nonzero-exit step=size";

fn read(code: Option<i32>, out: &str) -> Verdict {
    read_verdict("g", code, out.as_bytes())
}

fn unmeasured(v: &Verdict, reason: &str) {
    assert_eq!(v.outcome, Outcome::Unmeasured, "{v:?}");
    assert_eq!(v.exit_code(), 2);
    assert!(
        v.line.starts_with("GATE g UNMEASURED reason="),
        "{}",
        v.line
    );
    assert!(v.line.contains(reason), "{}", v.line);
}

#[test]
fn pass_fail_and_unmeasured_map_to_exit_codes() {
    for (code, line, outcome) in [
        (0, PASS, Outcome::Pass),
        (1, FAIL, Outcome::Fail),
        (2, UNM, Outcome::Unmeasured),
    ] {
        let v = read(Some(code), &format!("{line}\n"));
        assert_eq!(
            (v.outcome, v.exit_code(), v.line.as_str()),
            (outcome, code, line)
        );
    }
}

#[test]
fn no_or_two_verdict_lines_are_unmeasured() {
    unmeasured(&read(Some(0), ""), "verdict-missing");
    unmeasured(&read(Some(0), "hello\n"), "verdict-missing");
    unmeasured(
        &read(Some(0), &format!("{PASS}\n{PASS}\n")),
        "verdict-missing",
    );
}

#[test]
fn line_that_contradicts_the_exit_code_is_unmeasured() {
    for (code, line) in [(1, PASS), (0, FAIL), (2, PASS), (0, UNM)] {
        unmeasured(&read(Some(code), line), "contradicts");
    }
}

#[test]
fn unknown_exit_code_or_signal_is_unmeasured() {
    unmeasured(&read(Some(3), PASS), "unknown-exit-code");
    unmeasured(&read(Some(-1), PASS), "unknown-exit-code");
    unmeasured(&read(None, PASS), "killed-by-signal");
}

#[test]
fn wrong_gate_id_is_unmeasured() {
    unmeasured(
        &read(Some(0), &PASS.replace("GATE g", "GATE h")),
        "verdict-missing",
    );
}

#[test]
fn malformed_lines_are_unmeasured() {
    for bad in [
        "GATE g PASS predicate=p left=1 op=le",
        "GATE g PASS predicate=p left=1 op=le right=8000 extra=1",
        "GATE g PASS predicate=p  left=1 op=le right=8000",
        "GATE g PASS predicate=p left=a;b op=le right=8000",
        "GATE g PASS left=1 predicate=p op=le right=8000",
        "GATE g PASS predicate=p left= op=le right=8000",
        "GATE g MAYBE predicate=p left=1 op=le right=8000",
        "GATE g UNMEASURED reason=x",
        "GATE g",
        "gate g PASS predicate=p left=1 op=le right=8000",
    ] {
        unmeasured(&read(Some(0), bad), "verdict-missing");
    }
}

#[test]
fn non_utf8_output_is_unmeasured() {
    unmeasured(&read_verdict("g", Some(0), b"\xff\n"), "verdict-malformed");
}

mod run {
    use super::super::gate_run::{run_gate, GateRun};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    const OK: &str = "echo 'GATE g PASS predicate=p left=1 op=le right=2'";
    const LONG: Duration = Duration::from_secs(60);

    fn script(dir: &Path, name: &str, body: &str, mode: u32) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    /// ETXTBSY (a sibling fork holds the script open) retries here, not in product code.
    fn run(p: &Path, cwd: &Path, t: Duration) -> GateRun {
        let mut r = run_gate("g", p, cwd, t);
        for _ in 0..20 {
            if r.reason != Some("verdict-unreadable") {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            r = run_gate("g", p, cwd, t);
        }
        r
    }

    fn unmeasured_for(r: &GateRun, want: &str) {
        assert_eq!(r.reason, Some(want), "{r:?}");
        let line = format!("GATE g UNMEASURED reason={want} step=-");
        assert_eq!(r.verdict.line, line);
    }

    /// Poll `f` every 20 ms for up to 5 s; `None` if it never returns `Some`.
    fn poll<T>(mut f: impl FnMut() -> Option<T>) -> Option<T> {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let v = f();
            if v.is_some() || Instant::now() >= end {
                return v;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Dead = no /proc entry, or state `Z` (zombie) / `X` (dead) in /proc/<pid>/stat.
    fn assert_dead(pidfile: &Path) {
        let pid: u32 = poll(|| std::fs::read_to_string(pidfile).ok()?.trim().parse().ok())
            .expect("pid file never written");
        let dead = poll(
            || match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                Err(_) => Some(()),
                Ok(s) => s.rsplit_once(") ")?.1.starts_with(['Z', 'X']).then_some(()),
            },
        );
        assert!(dead.is_some(), "{pid} alive");
    }

    #[test]
    fn pass_script_missing_and_not_executable() {
        let d = tempfile::tempdir().unwrap();
        let ok = script(d.path(), "ok.sh", OK, 0o755);
        let r = run(&ok, d.path(), Duration::MAX);
        assert_eq!((r.reason, r.verdict.exit_code()), (None, 0), "{r:?}");
        let missing = run(&d.path().join("nope.sh"), d.path(), LONG);
        unmeasured_for(&missing, "script-missing");
        let nx = script(d.path(), "nx.sh", OK, 0o644);
        unmeasured_for(&run(&nx, d.path(), LONG), "script-not-executable");
    }

    #[test]
    fn timeout_kills_the_script() {
        let d = tempfile::tempdir().unwrap();
        let s = script(d.path(), "t.sh", "sleep 9 & echo $! > pid; sleep 25", 0o755);
        let t0 = Instant::now();
        let r = run(&s, d.path(), Duration::from_millis(500));
        assert!(t0.elapsed() < Duration::from_secs(15), "{:?}", t0.elapsed());
        unmeasured_for(&r, "run-timeout");
        assert_dead(&d.path().join("pid"));
    }

    #[test]
    fn backgrounded_child_dies_with_the_run() {
        let d = tempfile::tempdir().unwrap();
        let body = format!("sleep 9 & echo $! > pid; {OK}");
        let r = run(&script(d.path(), "bg.sh", &body, 0o755), d.path(), LONG);
        assert_eq!((r.reason, r.verdict.exit_code()), (None, 0), "{r:?}");
        assert_dead(&d.path().join("pid"));
    }
}
