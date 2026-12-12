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

/// Refuse an action whose output prints a verdict line.
///
/// A line with no BOM, DEL or C0 control character (tab excepted) is a verdict
/// line when its first whitespace token is `GATE`. A line that has any of them
/// is a verdict line when `GATE` appears anywhere in it once those characters
/// are deleted. Gates fail closed, so a coloured line that only mentions `GATE`
/// is refused on purpose.
pub fn check_output(stdout: &str) -> Result<(), Refusal> {
    match stdout.lines().find(|line| is_verdict_line(line)) {
        Some(line) => Err(Refusal::VerdictPrinted {
            line: line.to_string(),
        }),
        None => Ok(()),
    }
}

/// Whether `line` is a verdict line. See [`check_output`].
fn is_verdict_line(line: &str) -> bool {
    if line.chars().any(is_hidden) {
        line.chars()
            .filter(|c| !is_hidden(*c))
            .collect::<String>()
            .contains("GATE")
    } else {
        line.split_whitespace().next() == Some("GATE")
    }
}

/// A character a terminal may hide: a BOM, DEL, or a C0 control other than tab.
/// ESC, CR and every CSI byte are covered by the C0 range.
fn is_hidden(c: char) -> bool {
    c == '\u{feff}' || c == '\u{7f}' || (c < ' ' && c != '\t')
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
