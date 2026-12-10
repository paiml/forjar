//! `gate` resource kind, slice 3: read a script's verdict.
//!
//! Fail closed: everything except a well-formed verdict line that agrees with
//! the exit code is UNMEASURED. A gate that could not decide never reads as PASS.

/// The three verdicts; the exit code of `forjar` follows `exit_code`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// Captured stdout above this is UNMEASURED.
const STDOUT_CAP: usize = 64 * 1024;
/// How long to wait for leftover output once the script is gone or killed.
const DRAIN_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// A run's verdict, and the reason when forjar (not the script) decided UNMEASURED.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateRun {
    pub verdict: Verdict,
    pub reason: Option<&'static str>,
}

fn forjar_unmeasured(id: &str, reason: &'static str) -> GateRun {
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

/// Keep the first `STDOUT_CAP` bytes and keep reading (so the child never
/// blocks on a full pipe); report whether more arrived.
fn drain(mut r: impl std::io::Read) -> (Vec<u8>, bool) {
    let (mut keep, mut over, mut buf) = (Vec::new(), false, [0u8; 8192]);
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let room = STDOUT_CAP - keep.len();
                keep.extend_from_slice(&buf[..n.min(room)]);
                over |= n > room;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    (keep, over)
}

/// SIGKILL the script's process group (the script is its leader).
fn kill_group(pid: u32) {
    #[cfg(unix)]
    if let Ok(raw) = i32::try_from(pid) {
        if raw > 0 {
            let _ = nix::sys::signal::killpg(
                nix::unistd::Pid::from_raw(raw),
                nix::sys::signal::Signal::SIGKILL,
            );
        }
    }
}

/// The script must exist and be a regular file with an execute bit.
fn precheck(script: &std::path::Path) -> Option<&'static str> {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(script) {
        Err(e) => Some(spawn_reason(e.kind())),
        Ok(m) if !m.is_file() || m.permissions().mode() & 0o111 == 0 => {
            Some("script-not-executable")
        }
        Ok(_) => None,
    }
}

/// Wait for the child; on timeout (or a wait error) kill its group and say why.
fn wait_or_kill(
    child: &mut std::process::Child,
    timeout: std::time::Duration,
) -> Result<std::process::ExitStatus, &'static str> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Ok(st),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            other => {
                kill_group(child.id());
                let _ = child.wait();
                return Err(if other.is_err() {
                    "verdict-unreadable"
                } else {
                    "run-timeout"
                });
            }
        }
    }
}

/// Run gate `id`'s committed `script` directly (by its shebang) in `cwd`, with
/// null stdin, inherited stderr and captured stdout, and read its verdict.
/// On `timeout` the script's process group is killed. Never returns anything
/// but a verdict: every failure to measure is UNMEASURED.
pub fn run_gate(
    id: &str,
    script: &std::path::Path,
    cwd: &std::path::Path,
    timeout: std::time::Duration,
) -> GateRun {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::Stdio;
    let script = cwd.join(script);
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
    let Some(out) = child.stdout.take() else {
        kill_group(child.id());
        let _ = child.wait();
        return forjar_unmeasured(id, "verdict-unreadable");
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(drain(out));
    });
    let status = match wait_or_kill(&mut child, timeout) {
        Ok(st) => st,
        Err(reason) => {
            let _ = rx.recv_timeout(DRAIN_GRACE);
            return forjar_unmeasured(id, reason);
        }
    };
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
