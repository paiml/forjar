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
    use super::super::gate_run::{run_gate, GateRun, Outcome};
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

    /// A sibling thread's fork can hold the freshly written script open for
    /// writing (ETXTBSY at exec); that surfaces as `verdict-unreadable`, so the
    /// test retries, never the product code.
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

    fn reason(r: &GateRun, want: &str) {
        assert_eq!(r.reason, Some(want), "{r:?}");
        assert_eq!(r.verdict.outcome, Outcome::Unmeasured);
        assert_eq!(
            r.verdict.line,
            format!("GATE g UNMEASURED reason={want} step=-")
        );
    }

    fn gone(pid: &str) -> bool {
        !Path::new(&format!("/proc/{}", pid.trim())).exists()
    }

    #[test]
    fn passes_and_script_missing_and_not_executable() {
        let d = tempfile::tempdir().unwrap();
        let ok = script(d.path(), "ok.sh", OK, 0o755);
        let r = run(&ok, d.path(), LONG);
        assert_eq!((r.reason, r.verdict.exit_code()), (None, 0), "{r:?}");
        reason(
            &run(&d.path().join("nope.sh"), d.path(), LONG),
            "script-missing",
        );
        let nx = script(d.path(), "nx.sh", OK, 0o644);
        reason(&run(&nx, d.path(), LONG), "script-not-executable");
    }

    #[test]
    fn timeout_kills_script_even_with_grandchild_holding_stdout() {
        let d = tempfile::tempdir().unwrap();
        let (sp, gp) = (d.path().join("s.pid"), d.path().join("g.pid"));
        let body = format!(
            "echo $$ > {}\nsetsid sleep 25 &\necho $! > {}\nsleep 25",
            sp.display(),
            gp.display()
        );
        let s = script(d.path(), "t.sh", &body, 0o755);
        let t0 = Instant::now();
        let r = run(&s, d.path(), Duration::from_millis(500));
        let took = t0.elapsed();
        let grandchild = std::fs::read_to_string(&gp).unwrap();
        let _ = std::process::Command::new("kill")
            .arg(grandchild.trim())
            .status();
        reason(&r, "run-timeout");
        assert!(took < Duration::from_secs(15), "{took:?}");
        assert!(gone(&std::fs::read_to_string(&sp).unwrap()));
    }

    #[test]
    fn death_by_signal_is_script_signalled() {
        let d = tempfile::tempdir().unwrap();
        let s = script(d.path(), "k.sh", "kill -9 $$", 0o755);
        reason(&run(&s, d.path(), LONG), "script-signalled");
    }

    #[test]
    fn stdout_over_64_kib_is_unmeasured() {
        let d = tempfile::tempdir().unwrap();
        let body = "printf 'GATE g PASS predicate=p left='; head -c 70000 /dev/zero | tr '\\0' a; echo ' op=le right=2'";
        let s = script(d.path(), "big.sh", body, 0o755);
        reason(&run(&s, d.path(), LONG), "verdict-unreadable");
    }

    #[test]
    fn nothing_is_cached_between_runs() {
        let d = tempfile::tempdir().unwrap();
        let input = d.path().join("in");
        let body = format!(
            "if [ \"$(cat {})\" = a ]; then echo 'GATE g PASS predicate=p left=1 op=le right=2'; else echo 'GATE g FAIL predicate=p left=3 op=le right=2'; exit 1; fi",
            input.display()
        );
        let s = script(d.path(), "c.sh", &body, 0o755);
        std::fs::write(&input, "a").unwrap();
        assert_eq!(run(&s, d.path(), LONG).verdict.outcome, Outcome::Pass);
        std::fs::write(&input, "b").unwrap();
        assert_eq!(run(&s, d.path(), LONG).verdict.outcome, Outcome::Fail);
    }

    #[test]
    fn stdin_is_null() {
        let d = tempfile::tempdir().unwrap();
        let body = "if read -r x; then echo 'GATE g FAIL predicate=p left=1 op=le right=0'; exit 1; fi\necho 'GATE g PASS predicate=p left=0 op=le right=0'";
        let s = script(d.path(), "in.sh", body, 0o755);
        assert_eq!(
            run(&s, d.path(), Duration::from_secs(20)).verdict.outcome,
            Outcome::Pass
        );
    }

    #[test]
    fn cwd_is_honoured() {
        let (sd, wd) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let s = script(
            sd.path(),
            "w.sh",
            "echo \"GATE g PASS predicate=p left=$(pwd -P) op=le right=2\"",
            0o755,
        );
        let r = run(&s, wd.path(), LONG);
        let want = wd.path().canonicalize().unwrap();
        assert!(
            r.verdict.line.contains(&format!("left={}", want.display())),
            "{r:?}"
        );
    }
}
