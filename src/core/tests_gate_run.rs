//! Fail-closed cases for reading a gate verdict. Each planted fault must read
//! UNMEASURED (exit 2); only a well-formed agreeing verdict may PASS.

use super::gate_run::{
    observe_tool, params_unsupported, pin_check, read_verdict, run_gate_pinned, run_timeout,
    Outcome, Verdict,
};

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

#[test]
fn run_timeout_adds_one_second_per_step_and_a_30_second_base() {
    use std::time::Duration;
    assert_eq!(run_timeout(&[]), Duration::from_secs(30));
    assert_eq!(run_timeout(&[10]), Duration::from_secs(41));
    assert_eq!(run_timeout(&[10, 5]), Duration::from_secs(47));
    assert_eq!(run_timeout(&[0]), Duration::from_secs(31));
}

#[test]
fn run_timeout_saturates_instead_of_panicking() {
    let t = run_timeout(&[u64::MAX]);
    assert!(t >= std::time::Duration::from_secs(u64::MAX / 2), "{t:?}");
}

#[test]
fn params_unsupported_is_unmeasured_only_when_params_are_present() {
    let r = params_unsupported("g", true).expect("params present: a verdict");
    assert_eq!(r.verdict.outcome, Outcome::Unmeasured);
    assert_eq!(r.verdict.exit_code(), 2);
    assert_eq!(
        r.verdict.line,
        "GATE g UNMEASURED reason=params-unsupported step=-"
    );
    assert_eq!(r.reason, Some("params-unsupported"));
    assert!(params_unsupported("g", false).is_none());
}

mod run {
    use super::super::gate_run::{run_gate_unpinned_for_test, GateRun};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::time::{Duration, Instant};
    use tempfile::Builder;

    const OK: &str = "echo 'GATE g PASS predicate=p left=1 op=le right=2'";
    const LONG: Duration = Duration::from_secs(60);
    const TREE: &str = "sleep 9 & echo $! > pid; ";
    const BIG: &str = "head -c 70000 /dev/zero";
    const KILL: &str = "kill -9 $$";
    const CONTRA: &str = "GATE g UNMEASURED reason=verdict-contradicts-exit-code step=-";
    /// Write and run script `name`; ETXTBSY (a sibling fork holds it) retries here.
    fn go(d: &Path, name: &str, body: &str, mode: u32, t: Duration) -> GateRun {
        let p = d.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        let mut r = run_gate_unpinned_for_test("g", Path::new(name), d, t);
        for _ in 0..20 {
            if r.reason == Some("verdict-unreadable") {
                std::thread::sleep(Duration::from_millis(50));
                r = run_gate_unpinned_for_test("g", Path::new(name), d, t);
            }
        }
        r
    }
    fn unmeasured_for(r: &GateRun, want: &str) {
        assert_eq!(r.reason, Some(want), "{r:?}");
        let line = format!("GATE g UNMEASURED reason={want} step=-");
        assert_eq!(r.verdict.line, line);
    }
    fn poll<T>(mut f: impl FnMut() -> Option<T>) -> Option<T> {
        (0..250).find_map(|_| {
            let v = f();
            std::thread::sleep(Duration::from_millis(20));
            v
        })
    }
    /// Dead = no /proc entry, or state `Z`/`X` in /proc/<pid>/stat.
    fn assert_dead(pidfile: &Path) {
        let pid: u32 = poll(|| std::fs::read_to_string(pidfile).ok()?.trim().parse().ok())
            .expect("pid file never written");
        let stat = format!("/proc/{pid}/stat");
        let dead = poll(|| match std::fs::read_to_string(&stat) {
            Err(_) => Some(()),
            Ok(s) => s.rsplit_once(") ")?.1.starts_with(['Z', 'X']).then_some(()),
        });
        assert!(dead.is_some(), "{pid} alive");
    }
    #[test]
    fn pass_script_is_read() {
        let d = tempfile::tempdir().unwrap();
        let r = go(d.path(), "ok.sh", OK, 0o755, Duration::MAX);
        assert_eq!((r.reason, r.verdict.exit_code()), (None, 0), "{r:?}");
    }
    #[test]
    fn script_missing_is_unmeasured() {
        let d = tempfile::tempdir().unwrap();
        let miss = run_gate_unpinned_for_test("g", &d.path().join("nope.sh"), d.path(), LONG);
        unmeasured_for(&miss, "script-missing");
    }
    #[test]
    fn script_not_executable_is_unmeasured() {
        let d = tempfile::tempdir().unwrap();
        let nx = go(d.path(), "nx.sh", OK, 0o644, LONG);
        unmeasured_for(&nx, "script-not-executable");
    }
    #[test]
    fn killed_by_signal_is_unmeasured() {
        let d = tempfile::tempdir().unwrap();
        let sig = go(d.path(), "sig.sh", KILL, 0o755, LONG);
        unmeasured_for(&sig, "script-signalled");
    }
    #[test]
    fn changed_input_is_read_on_the_next_run() {
        // The script reads `input` on every run; the second run must see the new value.
        let d = tempfile::tempdir().unwrap();
        let body = format!(
            "read -r v < input; if [ \"$v\" -le 8000 ]; then echo '{}'; else echo '{}'; exit 1; fi",
            super::PASS,
            super::FAIL
        );
        std::fs::write(d.path().join("input"), "1\n").unwrap();
        let first = go(d.path(), "in.sh", &body, 0o755, LONG);
        assert_eq!(first.verdict.line, super::PASS, "{first:?}");
        std::fs::write(d.path().join("input"), "9000\n").unwrap();
        let second = run_gate_unpinned_for_test("g", Path::new("in.sh"), d.path(), LONG);
        assert_eq!(second.verdict.line, super::FAIL, "{second:?}");
        assert_eq!(second.verdict.exit_code(), 1);
    }
    #[test]
    fn timeout_kills_the_script() {
        let d = tempfile::tempdir().unwrap();
        let t0 = Instant::now();
        let half = Duration::from_millis(500);
        let r = go(d.path(), "t.sh", &format!("{TREE}sleep 25"), 0o755, half);
        unmeasured_for(&r, "run-timeout");
        assert!(t0.elapsed() < Duration::from_secs(15), "{:?}", t0.elapsed());
        assert_dead(&d.path().join("pid"));
    }
    #[test]
    fn backgrounded_child_dies_with_the_run() {
        let d = tempfile::tempdir().unwrap();
        let r = go(d.path(), "bg.sh", &format!("{TREE}{OK}"), 0o755, LONG);
        assert_eq!((r.reason, r.verdict.exit_code()), (None, 0), "{r:?}");
        assert_dead(&d.path().join("pid"));
    }
    #[test]
    fn pass_line_with_a_failing_exit_or_no_exit_is_unmeasured() {
        let d = tempfile::tempdir().unwrap();
        let nz = go(d.path(), "nz.sh", &format!("{OK}; exit 1"), 0o755, LONG);
        assert_eq!(nz.verdict.line, CONTRA);
        let sig = go(d.path(), "sig.sh", &format!("{OK}; {KILL}"), 0o755, LONG);
        unmeasured_for(&sig, "script-signalled");
        let big = go(d.path(), "big.sh", &format!("{OK}; {BIG}"), 0o755, LONG);
        unmeasured_for(&big, "verdict-unreadable");
    }
    #[test]
    fn relative_cwd_resolves_the_script() {
        // A pid-named dir in the test cwd; removed on drop, even when an assert fails.
        let pid = format!("gate-rel-{}-", std::process::id());
        let d = Builder::new().prefix(&pid).tempdir_in(".").unwrap();
        let rel = Path::new(d.path().file_name().unwrap());
        let r = go(rel, "gate.sh", OK, 0o755, LONG);
        assert_eq!((r.reason, r.verdict.exit_code()), (None, 0), "{r:?}");
    }
}

fn pin() -> String {
    "a".repeat(64)
}

#[test]
fn matching_digest_passes_the_pin_check() {
    let p = pin();
    assert!(pin_check("g", "bashrs", &p, Ok(&p)).is_none());
}

#[test]
fn one_hex_digit_off_is_unmeasured_naming_the_tool_and_both_digests() {
    let (p, seen) = (pin(), "a".repeat(63) + "b");
    let r = pin_check("g", "bashrs", &p, Ok(&seen)).expect("a verdict");
    let line = &r.verdict.line;
    assert!(line.contains("bashrs") && line.contains(&p) && line.contains(&seen));
    assert_eq!(r.reason, Some("tool-digest-mismatch"));
    let back = read_verdict("g", Some(2), line.as_bytes());
    assert_eq!(back.outcome, Outcome::Unmeasured, "{line}");
}

#[test]
fn tool_not_found_on_path_is_unmeasured_naming_the_tool() {
    let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
    let r = pin_check("g", "bashrs", &pin(), Err(gone)).expect("a verdict");
    assert_eq!(r.reason, Some("tool-not-found"));
    assert!(r.verdict.line.contains("tool-not-found:bashrs"));
}

#[test]
fn empty_or_not_64_lowercase_hex_pin_is_refused_as_malformed() {
    let seen = pin();
    let bad = [
        "".to_string(),
        "a".repeat(63),
        "a".repeat(63) + "g",
        "A".repeat(64),
    ];
    for p in &bad {
        let r = pin_check("g", "bashrs", p, Ok(&seen)).expect("a verdict");
        assert_eq!(r.reason, Some("pin-malformed"), "{p:?}");
    }
}

#[test]
fn upper_case_observed_digest_of_the_same_bytes_passes() {
    let p = pin();
    let seen = p.to_uppercase();
    assert!(pin_check("g", "bashrs", &p, Ok(&seen)).is_none());
}

/// A script that writes `started` before it prints a PASS verdict.
fn marking_script(dir: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("gate.sh");
    let body = "#!/bin/sh\ntouch started\necho 'GATE g PASS predicate=p left=1 op=le right=2'\n";
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[test]
fn a_broken_pin_never_starts_the_script_and_a_held_pin_does() {
    let d = tempfile::tempdir().unwrap();
    let script = marking_script(d.path());
    // `sh` is on every PATH: its real digest is the held pin; one digit off is the broken one.
    let held_pin = observe_tool("sh").expect("sh on PATH");
    let first = if held_pin.starts_with('a') { "b" } else { "a" };
    let broken_pin = first.to_string() + &held_pin[1..];
    let timeout = std::time::Duration::from_secs(20);
    let broken = run_gate_pinned("g", "sh", &broken_pin, &script, d.path(), timeout);
    assert_eq!(broken.reason, Some("tool-digest-mismatch"), "{broken:?}");
    let started = d.path().join("started");
    assert!(!started.exists(), "the script ran on a broken pin");
    let mut held = run_gate_pinned("g", "sh", &held_pin, &script, d.path(), timeout);
    for _ in 0..20 {
        // ETXTBSY: a sibling fork still holds the freshly written script.
        if held.reason != Some("verdict-unreadable") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        held = run_gate_pinned("g", "sh", &held_pin, &script, d.path(), timeout);
    }
    assert_eq!(held.reason, None, "{held:?}");
    assert!(started.exists(), "a held pin must let the script run");
}

#[test]
fn a_tool_not_on_path_never_starts_the_script() {
    let d = tempfile::tempdir().unwrap();
    let script = marking_script(d.path());
    let timeout = std::time::Duration::from_secs(20);
    let gone = run_gate_pinned(
        "g",
        "forjar-no-such-tool",
        &pin(),
        &script,
        d.path(),
        timeout,
    );
    assert_eq!(gone.reason, Some("tool-not-found"), "{gone:?}");
    assert!(gone.verdict.line.contains("forjar-no-such-tool"));
    assert!(
        !d.path().join("started").exists(),
        "the script ran without its tool"
    );
}

#[test]
fn mismatched_digest_through_the_pinned_runner_is_unmeasured_and_never_runs() {
    let d = tempfile::tempdir().unwrap();
    let script = marking_script(d.path());
    let held = observe_tool("sh").expect("sh on PATH");
    let wrong = if held.starts_with('0') { "1" } else { "0" }.to_string() + &held[1..];
    let timeout = std::time::Duration::from_secs(20);
    let r = run_gate_pinned("g", "sh", &wrong, &script, d.path(), timeout);
    assert_eq!(r.verdict.outcome, Outcome::Unmeasured, "{r:?}");
    assert!(!d.path().join("started").exists(), "the script ran");
}
