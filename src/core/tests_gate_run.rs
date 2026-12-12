//! Fail-closed cases for reading a gate verdict. Each planted fault must read
//! UNMEASURED (exit 2); only a well-formed agreeing verdict may PASS.

use super::gate_run::{params_unsupported, read_verdict, run_timeout, Outcome, Verdict};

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

mod pin {
    use super::super::gate_run::{observe_tool, pin_check};
    use crate::core::error::ForjarError;
    use std::ffi::OsStr;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    const BYTES: &[u8] = b"pinned bytes";

    /// Writes `BYTES` as `name` with `mode`; returns its path.
    fn file(dir: &Path, name: &str, mode: u32) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, BYTES).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    #[test]
    fn matching_digest_passes_and_the_lookup_returns_the_absolute_file() {
        let d = tempfile::tempdir().unwrap();
        let want = file(d.path(), "tool", 0o755);
        let seen = observe_tool("tool", Some(d.path().as_os_str())).expect("found");
        assert_eq!((&seen.path, seen.path.is_absolute()), (&want, true));
        let pinned = blake3::hash(BYTES).to_hex().to_string();
        assert!(pin_check("g", "tool", &pinned, Ok(&seen.digest)).is_none());
    }

    #[test]
    fn a_pin_that_differs_is_malformed_or_unobservable_and_is_unmeasured() {
        let (p, seen) = ("a".repeat(64), "a".repeat(63) + "b");
        let r = pin_check("g", "bashrs", &p, Ok(&seen)).expect("a verdict");
        assert_eq!(r.reason, Some("tool-digest-mismatch"));
        assert!(r.verdict.line.contains(&format!("bashrs:{p}:{seen}")));
        for bad in [String::new(), "a".repeat(63), "A".repeat(64)] {
            let r = pin_check("g", "bashrs", &bad, Ok(&seen)).expect("a verdict");
            assert_eq!(r.reason, Some("pin-malformed"), "{bad:?}");
        }
        let why = ForjarError::validation("tool-not-found:bashrs");
        let r = pin_check("g", "bashrs", &p, Err(&why)).expect("a verdict");
        let want = "GATE g UNMEASURED reason=tool-unobservable:tool-not-found:bashrs step=-";
        assert_eq!(r.verdict.line, want);
    }

    #[test]
    fn a_tool_not_on_path_is_unmeasured_and_names_the_tool() {
        let d = tempfile::tempdir().unwrap();
        let why = observe_tool("nope-tool", Some(d.path().as_os_str())).expect_err("not on PATH");
        let r = pin_check("g", "nope-tool", &"a".repeat(64), Err(&why)).expect("a verdict");
        let want = "GATE g UNMEASURED reason=tool-unobservable:tool-not-found:nope-tool step=-";
        assert_eq!(
            (r.reason, r.verdict.line.as_str()),
            (Some("tool-unobservable"), want)
        );
    }

    #[test]
    fn an_uppercase_observed_digest_of_the_same_bytes_passes() {
        let d = tempfile::tempdir().unwrap();
        file(d.path(), "tool", 0o755);
        let seen = observe_tool("tool", Some(d.path().as_os_str())).expect("found");
        let pinned = blake3::hash(BYTES).to_hex().to_string();
        let upper = seen.digest.to_ascii_uppercase();
        assert_ne!(upper, seen.digest);
        assert!(pin_check("g", "tool", &pinned, Ok(&upper)).is_none());
    }

    #[test]
    fn every_refusal_names_the_tool_and_what_refused_it() {
        let (d, e) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        file(d.path(), "locked", 0o600);
        file(e.path(), "locked", 0o755);
        std::fs::create_dir(d.path().join("bin")).unwrap();
        file(&d.path().join("bin"), "tool", 0o755); // `bin/tool` exists, yet is refused
        let both = std::env::join_paths([d.path(), e.path()]).unwrap();
        let (one, both) = (d.path().to_str().unwrap(), both.to_str().unwrap());
        for (tool, path, want) in [
            ("bin/tool", Some(one), "tool-unsearchable:bin/tool"),
            ("", Some(one), "tool-unsearchable:"),
            (".", Some(one), "tool-unsearchable:."),
            ("..", Some(one), "tool-unsearchable:.."),
            ("sh", None, "path-unresolvable:sh:unset"),
            ("sh", Some(""), "path-unresolvable:sh:empty"),
            ("sh", Some(":/usr/bin"), "path-unresolvable:sh:empty"),
            ("sh", Some("/usr/bin:"), "path-unresolvable:sh:empty"),
            ("sh", Some("bin:/usr/bin"), "path-unresolvable:sh:bin"),
            ("sh", Some("/usr/bin:./bin"), "path-unresolvable:sh:./bin"),
            ("nope", Some(one), "tool-not-found:nope"),
            ("locked", Some(one), "tool-unusable:locked"),
            // The first entry holds an unrunnable file: the lookup stops there.
            ("locked", Some(both), "tool-unusable:locked"),
        ] {
            let got = observe_tool(tool, path.map(OsStr::new)).map_err(ForjarError::into_message);
            assert_eq!(got, Err(want.to_string()), "{tool} {path:?}");
        }
    }

    #[test]
    fn may_exec_table() {
        use super::super::gate_run::may_exec;
        // mode, file uid, file gid, euid, egid, supplementary groups, runs
        type Row = (u32, u32, u32, u32, u32, &'static [u32], bool);
        let rows: [Row; 9] = [
            (0o100, 1000, 0, 1000, 1000, &[], true),  // owner x
            (0o010, 1000, 0, 1000, 1000, &[], false), // owner match: group bits do not apply
            (0o010, 0, 1000, 1000, 1000, &[], true),  // group x via egid
            (0o010, 0, 27, 1000, 1000, &[27], true),  // group x via a supplementary gid
            (0o705, 0, 27, 1000, 1000, &[27], false), // group class wins: its bits are 0
            (0o001, 0, 0, 1000, 1000, &[], true),     // other x
            (0o644, 1000, 1000, 0, 0, &[], false),    // root, no x bit
            (0o001, 1000, 1000, 0, 0, &[], true),     // root, any x bit
            (0o005, 1000, 0, 1000, 1000, &[], false), // owner match: other bits do not apply
        ];
        for (mode, owner, group, euid, egid, sup, runs) in rows {
            let got = may_exec(mode, owner, group, euid, egid, sup);
            assert_eq!(
                got, runs,
                "{mode:o} {owner}:{group} euid={euid} groups={sup:?}"
            );
        }
    }

    #[test]
    fn may_exec_known_table() {
        use super::super::gate_run::may_exec_known;
        // mode, file uid, file gid, euid, egid, supplementary groups, groups known, runs.
        // Caller: euid 1000, egid 20, supplementary gid 80 (admin), file root:admin.
        type Row = (u32, u32, u32, u32, u32, &'static [u32], bool, bool);
        let rows: [Row; 6] = [
            // Apple: groups unknown. The 80 membership is invisible here, so the file
            // runs only when the group and other classes both grant execute.
            (0o601, 0, 80, 1000, 20, &[], false, false), // group class 0: refused
            (0o611, 0, 80, 1000, 20, &[], false, true),  // group and other both grant
            (0o610, 0, 80, 1000, 20, &[], false, false), // other class 0: refused
            // Linux: groups read, so the group class decides.
            (0o601, 0, 80, 1000, 20, &[80], true, false), // member: group class 0 denies
            (0o611, 0, 80, 1000, 20, &[80], true, true),  // member: group class grants
            (0o601, 0, 27, 1000, 20, &[27], true, false), // supplementary gid, group class 0
        ];
        for (mode, owner, group, euid, egid, sup, known, runs) in rows {
            let got = may_exec_known(mode, owner, group, euid, egid, sup, known);
            assert_eq!(
                got, runs,
                "{mode:o} {owner}:{group} euid={euid} egid={egid} groups={sup:?} known={known}"
            );
        }
    }
}

mod run {
    use super::super::gate_run::{run_gate, GateRun};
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
        let mut r = run_gate("g", Path::new(name), d, t);
        for _ in 0..20 {
            if r.reason == Some("verdict-unreadable") {
                std::thread::sleep(Duration::from_millis(50));
                r = run_gate("g", Path::new(name), d, t);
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
        let miss = run_gate("g", &d.path().join("nope.sh"), d.path(), LONG);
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
        let second = run_gate("g", Path::new("in.sh"), d.path(), LONG);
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
