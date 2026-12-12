//! `action` resource kind: one refusal message per guard reason (#2025, master #1900).
//!
//! Pure text. A [`Refusal`] from [`super::action_guard`] becomes one line that
//! names the action; a gate block also names the gate id and its outcome.

use super::action_guard::Refusal;
use super::gate_run::Outcome;

/// The message for an action the guard refused. The action id is printed as
/// given, with no quoting or escaping.
pub fn refusal_message(action: &str, refusal: &Refusal) -> String {
    match refusal {
        Refusal::NoGate => {
            format!("action '{action}' refused: depends_on names no gate, so it cannot run")
        }
        Refusal::Blocked { gate, outcome } => format!(
            "action '{action}' refused: gate {gate} reads {}, so it did not run",
            outcome_word(*outcome)
        ),
        Refusal::VerdictPrinted { .. } => format!(
            "action '{action}' refused: its output printed a GATE verdict line; only a gate may print one"
        ),
        Refusal::Drift => format!(
            "action '{action}' refused: the committed script differs from the generated script (drift)"
        ),
    }
}

/// The verdict word a gate reads in a refusal message.
fn outcome_word(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Pass => "PASS",
        Outcome::Fail => "FAIL",
        Outcome::Unmeasured => "UNMEASURED",
    }
}
