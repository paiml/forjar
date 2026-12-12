//! `gate` resource kind, slice 3: read a script's verdict.
//!
//! Fail closed: everything except a well-formed verdict line that agrees with
//! the exit code is UNMEASURED. A gate that could not decide never reads as PASS.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use crate::core::error::ForjarError;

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
pub fn run_gate(id: &str, script: &Path, cwd: &Path, timeout: Duration) -> GateRun {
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

/// The file the shell runs (absolute: the runner spawns it) and its lowercase BLAKE3 hex.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    pub path: PathBuf,
    pub digest: String,
}

/// Resolve `tool` on `path` as the shell does and digest the file found. Refusals are
/// errors, never a fall-through: a name the shell does not PATH-search (empty, `.`, `..`,
/// `/`), PATH unset, a bad entry, a file the euid cannot run, unreadable bytes.
pub fn observe_tool(tool: &str, path: Option<&OsStr>) -> Result<Observed, ForjarError> {
    #[cfg(not(target_vendor = "apple"))]
    use nix::unistd::getgroups;
    use nix::unistd::{getegid, geteuid};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    if matches!(tool, "" | "." | "..") || tool.contains('/') {
        return Err(ForjarError::validation(format!("tool-unsearchable:{tool}")));
    }
    let unresolved = |why: &str| ForjarError::validation(format!("path-unresolvable:{tool}:{why}"));
    let Some(path) = path else {
        return Err(unresolved("unset"));
    };
    let dirs: Vec<&[u8]> = path.as_bytes().split(|&b| b == b':').collect();
    if let Some(bad) = dirs.iter().find(|d| d.first() != Some(&b'/')) {
        let entry = String::from_utf8_lossy(bad);
        let shown: &str = if entry.is_empty() { "empty" } else { &entry };
        return Err(unresolved(shown));
    }
    let (uid, gid) = (geteuid().as_raw(), getegid().as_raw());
    #[cfg(not(target_vendor = "apple"))]
    let groups = getgroups().map_err(|_| unresolved("groups"))?;
    #[cfg(not(target_vendor = "apple"))]
    let groups: Vec<u32> = groups.into_iter().map(|g| g.as_raw()).collect();
    // Apple targets: nix does not export getgroups there, so the list stays empty and
    // `may_exec_known` refuses any group other than the egid it cannot verify.
    #[cfg(target_vendor = "apple")]
    let groups: Vec<u32> = Vec::new();
    for dir in dirs {
        let file = Path::new(OsStr::from_bytes(dir)).join(tool);
        let Ok(meta) = std::fs::metadata(&file) else {
            continue;
        };
        let unusable = || ForjarError::validation(format!("tool-unusable:{tool}"));
        let runs = may_exec_known(
            meta.mode(),
            meta.uid(),
            meta.gid(),
            uid,
            gid,
            &groups,
            !cfg!(target_vendor = "apple"),
        );
        if !meta.is_file() || !runs {
            return Err(unusable());
        }
        let bytes = std::fs::read(&file).map_err(|_| unusable())?;
        let digest = blake3::hash(&bytes).to_hex().to_string();
        return Ok(Observed { path: file, digest });
    }
    Err(ForjarError::validation(format!("tool-not-found:{tool}")))
}

/// Root: any execute bit. Else the owner, group (egid or a supplementary gid) or other class.
pub fn may_exec(mode: u32, owner: u32, group: u32, euid: u32, egid: u32, groups: &[u32]) -> bool {
    let bits = if euid == 0 {
        0o111
    } else if owner == euid {
        0o100
    } else if group == egid || groups.contains(&group) {
        0o010
    } else {
        0o001
    };
    mode & bits != 0
}

/// `may_exec` for a caller whose supplementary groups may be unreadable (`groups_known`
/// false, on Apple targets). A file whose group is not the egid is judged by the group
/// class only when the caller is a member, which cannot be told here. So it runs only
/// when the group class and the other class both grant execute.
pub fn may_exec_known(
    mode: u32,
    owner: u32,
    group: u32,
    euid: u32,
    egid: u32,
    groups: &[u32],
    groups_known: bool,
) -> bool {
    if !groups_known && euid != 0 && owner != euid && group != egid {
        return (mode & 0o011) == 0o011;
    }
    may_exec(mode, owner, group, euid, egid, groups)
}

/// A pin is 64 lowercase hex characters.
fn is_pin(pin: &str) -> bool {
    pin.len() == 64 && pin.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Pin comparison before a gate script runs (forjar#2041). `None`: the digest is
/// pinned and the script may run. `Some`: UNMEASURED; the script must not start.
/// A refused lookup (`observe_tool`'s error) is UNMEASURED too.
pub fn pin_check(
    id: &str,
    tool: &str,
    expected: &str,
    observed: Result<&str, &ForjarError>,
) -> Option<GateRun> {
    let refuse = |reason: &'static str, detail: String| GateRun {
        verdict: Verdict::unmeasured(id, &format!("{reason}:{detail}")),
        reason: Some(reason),
    };
    if !is_pin(expected) {
        return Some(refuse("pin-malformed", tool.to_string()));
    }
    match observed {
        Ok(seen) if seen.eq_ignore_ascii_case(expected) => None,
        Ok(seen) => Some(refuse(
            "tool-digest-mismatch",
            format!("{tool}:{expected}:{seen}"),
        )),
        Err(why) => Some(refuse("tool-unobservable", why.message().to_string())),
    }
}
