//! `action` resource kind, slice 2: the guard decision (#1946).
//!
//! An action may run only when every gate in its `depends_on` reads PASS. Fail
//! closed: a gate with no recorded verdict reads as UNMEASURED, and an action
//! with no gate among its dependencies never runs.

use std::collections::{HashMap, HashSet};

use super::gate_run::Outcome;

/// Why an action may not run, or may not stand once it has run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// `depends_on` names no gate at all.
    NoGate,
    /// The first guarding gate, in `depends_on` order, that did not read PASS.
    Blocked { gate: String, outcome: Outcome },
    /// The action's output contains a `GATE ...` verdict line: only a gate may
    /// print one. `line` is the first such line.
    VerdictPrinted { line: String },
}

/// Refuse an action whose output prints a verdict line. A line is a verdict
/// line when its first whitespace-separated token is `GATE`, once any leading
/// BOM, carriage return, ANSI CSI sequence or stray ESC is skipped.
pub fn check_output(stdout: &str) -> Result<(), Refusal> {
    match stdout
        .lines()
        .find(|line| first_token(line) == Some("GATE"))
    {
        Some(line) => Err(Refusal::VerdictPrinted {
            line: line.to_string(),
        }),
        None => Ok(()),
    }
}

/// The first whitespace token of `line` after its leading display-only prefixes.
fn first_token(line: &str) -> Option<&str> {
    let mut rest = line;
    loop {
        if let Some(next) = rest
            .strip_prefix('\u{feff}')
            .or_else(|| rest.strip_prefix('\r'))
        {
            rest = next;
        } else if let Some(next) = csi_rest(rest) {
            rest = next;
        } else if let Some(next) = stray_esc_rest(rest) {
            rest = next;
        } else {
            return rest.split_whitespace().next();
        }
    }
}

/// `s` without a stray ESC: a lone ESC, or `ESC [` that does not open a complete
/// CSI. A terminal drops these bytes and shows the token behind them. The `[`
/// case also drops the parameter and intermediate bytes after it, and the final
/// byte that ends them. `None` when `s` does not start with ESC. Every byte
/// tested is ASCII, so the cut falls on a char boundary.
fn stray_esc_rest(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.first() != Some(&0x1b) {
        return None;
    }
    let mut i = 1;
    if bytes.get(1) == Some(&b'[') {
        i = 2;
        while i < bytes.len() && (0x20..=0x3f).contains(&bytes[i]) {
            i += 1;
        }
        if matches!(bytes.get(i), Some(0x40..=0x7e)) {
            i += 1;
        }
    }
    Some(&s[i..])
}

/// `s` without a leading CSI sequence `ESC [ params intermediates final`, or
/// `None` when `s` does not start with one. Every byte tested is ASCII, so the
/// cut falls on a char boundary.
fn csi_rest(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.len() < 2 || bytes[0] != 0x1b || bytes[1] != b'[' {
        return None;
    }
    let mut i = 2;
    while i < bytes.len() && (0x30..=0x3f).contains(&bytes[i]) {
        i += 1;
    }
    while i < bytes.len() && (0x20..=0x2f).contains(&bytes[i]) {
        i += 1;
    }
    match bytes.get(i) {
        Some(0x40..=0x7e) => Some(&s[i + 1..]),
        _ => None,
    }
}

/// Decide whether an action with `depends_on` may run. Only entries in `gates`
/// guard it; other dependencies are ignored. `verdicts` holds the outcome each
/// gate read this run; a gate absent from it reads UNMEASURED.
pub fn may_run(
    depends_on: &[String],
    gates: &HashSet<String>,
    verdicts: &HashMap<String, Outcome>,
) -> Result<(), Refusal> {
    let guards: Vec<&String> = depends_on.iter().filter(|d| gates.contains(*d)).collect();
    if guards.is_empty() {
        return Err(Refusal::NoGate);
    }
    for gate in guards {
        let outcome = verdicts.get(gate).copied().unwrap_or(Outcome::Unmeasured);
        if outcome != Outcome::Pass {
            return Err(Refusal::Blocked {
                gate: gate.clone(),
                outcome,
            });
        }
    }
    Ok(())
}
