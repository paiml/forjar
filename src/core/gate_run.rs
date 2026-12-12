//! `gate` resource kind, slice 3: read a script's verdict.
//!
//! Fail closed: everything except a well-formed verdict line that agrees with
//! the exit code is UNMEASURED. A gate that could not decide never reads as PASS.

use std::path::Path;
use std::process::{Child, ChildStdout, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// The three verdicts; the exit code of `forjar` follows `exit_code`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Outcome {
    Pass,
    Fail,
    Unmeasured,
}

/// A verdict and the single `GATE ...` line that reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub outcome: Outcome,
    pub line: String,
}

impl Verdict {
    /// 0 for PASS, 1 for FAIL, 2 for UNMEASURED.
    pub fn exit_code(&self) -> i32 {
        match self.outcome {
            Outcome::Pass => 0,
            Outcome::Fail => 1,
            Outcome::Unmeasured => 2,
        }
    }

    fn unmeasured(id: &str, reason: &str) -> Verdict {
        Verdict {
            outcome: Outcome::Unmeasured,
            line: format!("GATE {id} UNMEASURED reason={reason} step=-"),
        }
    }
}

fn value_ok(v: &str) -> bool {
    !v.is_empty()
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/@+-%".contains(&b))
}

/// `key=value` fields in order, every value in the encoded alphabet.
fn fields_ok(parts: &[&str], keys: &[&str]) -> bool {
    parts.len() == keys.len()
        && parts.iter().zip(keys).all(|(p, k)| {
            p.strip_prefix(*k)
                .and_then(|r| r.strip_prefix('='))
                .is_some_and(value_ok)
        })
}

/// Read stdout as the one verdict line for gate `id`: the outcome it names.
fn parse_line(id: &str, stdout: &str) -> Option<Outcome> {
    let line = stdout.strip_suffix('\n').unwrap_or(stdout);
    let parts: Vec<&str> = line.split(' ').collect();
    if parts.len() < 3 || parts[0] != "GATE" || parts[1] != id {
        return None;
    }
    let (outcome, keys): (Outcome, &[&str]) = match parts[2] {
        "PASS" => (Outcome::Pass, &["predicate", "left", "op", "right"]),
        "FAIL" => (Outcome::Fail, &["predicate", "left", "op", "right"]),
        "UNMEASURED" => (Outcome::Unmeasured, &["reason", "step"]),
        _ => return None,
    };
    fields_ok(&parts[3..], keys).then_some(outcome)
}

/// Read a finished run: exit code (`None` when a signal ended it) and stdout
/// must tell the same story.
pub fn read_verdict(id: &str, code: Option<i32>, stdout: &[u8]) -> Verdict {
    let Some(code) = code else {
        return Verdict::unmeasured(id, "killed-by-signal");
    };
    let want = match code {
        0 => Outcome::Pass,
        1 => Outcome::Fail,
        2 => Outcome::Unmeasured,
        _ => return Verdict::unmeasured(id, "unknown-exit-code"),
    };
    let Ok(text) = std::str::from_utf8(stdout) else {
        return Verdict::unmeasured(id, "verdict-malformed");
    };
    match parse_line(id, text) {
        Some(got) if got == want => Verdict {
            outcome: got,
            line: text.trim_end_matches('\n').to_string(),
        },
        Some(_) => Verdict::unmeasured(id, "verdict-contradicts-exit-code"),
        None => Verdict::unmeasured(id, "verdict-missing-or-malformed"),
    }
}

const STDOUT_CAP: usize = 64 * 1024;
const DRAIN_GRACE: Duration = Duration::from_secs(2);
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateRun {
    pub verdict: Verdict,
    pub reason: Option<&'static str>,
}
pub(crate) fn forjar_unmeasured(id: &str, reason: &'static str) -> GateRun {
    GateRun {
        verdict: Verdict::unmeasured(id, reason),
        reason: Some(reason),
    }
}
fn spawn_reason(kind: std::io::ErrorKind) -> &'static str {
    match kind {
        std::io::ErrorKind::NotFound => "script-missing",
        std::io::ErrorKind::PermissionDenied => "script-not-executable",
        _ => "verdict-unreadable",
    }
}
fn drain(mut r: impl std::io::Read) -> (Vec<u8>, bool) {
    let (mut keep, mut over, mut buf) = (Vec::new(), false, [0u8; 8192]);
    loop {
        match r.read(&mut buf) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Ok(0) | Err(_) => break,
            Ok(n) => {
                over |= n > STDOUT_CAP - keep.len();
                keep.extend_from_slice(&buf[..n.min(STDOUT_CAP - keep.len())]);
            }
        }
    }
    (keep, over)
}
fn kill_group(child: &mut Child) {
    if let Ok(raw @ 2..) = i32::try_from(child.id()) {
        let pgid = nix::unistd::Pid::from_raw(raw);
        if pgid != nix::unistd::getpgrp() {
            let _ = nix::sys::signal::killpg(pgid, nix::sys::signal::Signal::SIGKILL);
        }
    }
    let _ = child.wait();
}
fn precheck(script: &Path) -> Option<&'static str> {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(script) {
        Err(e) => Some(spawn_reason(e.kind())),
        Ok(m) if m.is_file() && m.permissions().mode() & 0o111 != 0 => None,
        Ok(_) => Some("script-not-executable"),
    }
}
/// Wait for the child; on timeout (or a wait error) kill its group and say why.
fn wait_or_kill(child: &mut Child, timeout: Duration) -> Result<ExitStatus, &'static str> {
    let deadline = Instant::now().checked_add(timeout); // overflow: no deadline
    let why = loop {
        match child.try_wait() {
            Ok(Some(st)) => return Ok(st),
            Ok(None) if deadline.is_none_or(|d| Instant::now() < d) => {}
            Ok(None) => break "run-timeout",
            Err(_) => break "verdict-unreadable",
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    kill_group(child);
    Err(why)
}

/// Run gate `id`'s `script` in `cwd`; on `timeout` kill its group. Failures are UNMEASURED.
/// Only `run_gate_pinned` calls this: nothing runs a script without its pin check.
fn run_gate(id: &str, script: &Path, cwd: &Path, timeout: Duration) -> GateRun {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    // The child chdirs into `cwd` before exec: the program path must be absolute.
    let Ok(script) = std::path::absolute(cwd.join(script)) else {
        return forjar_unmeasured(id, "script-path-unresolvable");
    };
    if let Some(reason) = precheck(&script) {
        return forjar_unmeasured(id, reason);
    }
    let spawned = std::process::Command::new(&script)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .process_group(0)
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => return forjar_unmeasured(id, spawn_reason(e.kind())),
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let reader =
        |out: ChildStdout| std::thread::Builder::new().spawn(move || tx.send(drain(out)).ok());
    if !matches!(child.stdout.take().map(reader), Some(Ok(_))) {
        kill_group(&mut child);
        return forjar_unmeasured(id, "verdict-unreadable");
    }
    let status = match wait_or_kill(&mut child, timeout) {
        Ok(st) => st,
        Err(reason) => return forjar_unmeasured(id, reason),
    };
    kill_group(&mut child);
    if status.signal().is_some() {
        return forjar_unmeasured(id, "script-signalled");
    }
    match rx.recv_timeout(DRAIN_GRACE) {
        Ok((bytes, false)) => GateRun {
            verdict: read_verdict(id, status.code(), &bytes),
            reason: None,
        },
        _ => forjar_unmeasured(id, "verdict-unreadable"),
    }
}

/// Test-only raw runner for the fail-closed reading tests; production uses `run_gate_pinned`.
#[cfg(test)]
pub(super) fn run_gate_unpinned_for_test(
    id: &str,
    script: &Path,
    cwd: &Path,
    timeout: Duration,
) -> GateRun {
    run_gate(id, script, cwd, timeout)
}

/// Time budget for a gate run: each step's timeout plus one second, plus 30
/// seconds. Saturates at `u64::MAX` seconds instead of overflowing.
pub fn run_timeout(step_timeouts_s: &[u64]) -> Duration {
    let secs = step_timeouts_s
        .iter()
        .fold(30u64, |sum, s| sum.saturating_add(s.saturating_add(1)));
    Duration::from_secs(secs)
}

/// A gate whose spec carries params cannot run yet: its verdict is UNMEASURED.
pub fn params_unsupported(id: &str, has_params: bool) -> Option<GateRun> {
    has_params.then(|| forjar_unmeasured(id, "params-unsupported"))
}

/// Pin check before a gate script runs (forjar#2041). `None`: the observed
/// digest is the pinned one and the script may run. `Some`: UNMEASURED, and
/// the script must not start. A pin is 64 lowercase hex characters.
pub fn pin_check(
    id: &str,
    tool: &str,
    expected: &str,
    observed: Result<&str, std::io::Error>,
) -> Option<GateRun> {
    let refuse = |reason: &'static str, detail: String| GateRun {
        verdict: Verdict::unmeasured(id, &format!("{reason}:{detail}")),
        reason: Some(reason),
    };
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    if expected.len() != 64 || !expected.bytes().all(hex) {
        return Some(refuse("pin-malformed", tool.to_string()));
    }
    match observed {
        Ok(seen) if seen.eq_ignore_ascii_case(expected) => None,
        Ok(seen) => Some(refuse(
            "tool-digest-mismatch",
            format!("{tool}:{expected}:{seen}"),
        )),
        Err(_) => Some(refuse("tool-not-found", tool.to_string())),
    }
}

/// BLAKE3 hex digest of the first executable `tool` on `PATH`, the form the
/// `.b3` sidecars use. Not found or unreadable: `Err`.
pub(super) fn observe_tool(tool: &str) -> std::io::Result<String> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path)
        .map(|dir| dir.join(tool))
        .find(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .ok_or(std::io::ErrorKind::NotFound)?;
    Ok(blake3::hash(&std::fs::read(found)?).to_hex().to_string())
}

/// Run gate `id`'s `script` only when the digest of `tool` on `PATH` is `expected`
/// (forjar#2041). The digest is observed here, not supplied by the caller. A
/// broken pin, a missing tool or a malformed pin is UNMEASURED and the script
/// never starts. This is the only runner of a gate script.
pub fn run_gate_pinned(
    id: &str,
    tool: &str,
    expected: &str,
    script: &Path,
    cwd: &Path,
    timeout: Duration,
) -> GateRun {
    let seen = observe_tool(tool);
    let observed = seen.as_deref().map_err(|e| std::io::Error::from(e.kind()));
    pin_check(id, tool, expected, observed).unwrap_or_else(|| run_gate(id, script, cwd, timeout))
}
