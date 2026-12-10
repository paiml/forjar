//! `gate` resource kind, slice 3: run the committed script and read its verdict.
//!
//! Fail closed: everything except a well-formed verdict line that agrees with
//! the exit code is UNMEASURED. A gate that could not decide never reads as PASS.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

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

/// Judge a finished run: exit code and stdout must tell the same story.
fn judge(id: &str, code: Option<i32>, stdout: &[u8]) -> Verdict {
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

/// Run the committed `script` for gate `id`, killing it after `timeout`.
pub fn run_gate(id: &str, script: &Path, timeout: Duration) -> Verdict {
    let spawned = Command::new(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn();
    let Ok(mut child) = spawned else {
        return Verdict::unmeasured(id, "script-cannot-start");
    };
    let mut pipe = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let out = reader.join().unwrap_or_default();
    match status {
        Some(s) => judge(id, s.code(), &out),
        None => Verdict::unmeasured(id, "timeout-or-wait-failed"),
    }
}
