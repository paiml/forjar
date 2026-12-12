use std::collections::BTreeMap;

use crate::core::gate_run::{Outcome, Verdict};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Case {
    Pass,
    Fail,
    Unmeasured,
    Falsifier,
}

pub const EXPECTED: [(Case, Outcome); 4] = [
    (Case::Pass, Outcome::Pass),
    (Case::Fail, Outcome::Fail),
    (Case::Unmeasured, Outcome::Unmeasured),
    (Case::Falsifier, Outcome::Fail),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    GreenNotPass(Outcome),
    RedNotFail,
    CauseMismatch,
    CaseNotProven(Case),
    CaseOutcome(Case, Outcome, Outcome),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub gate: String,
    pub predicate: String,
    pub contract_commit: String,
    pub script_hash: String,
    pub falsifier_target_hash: String,
    pub falsifier_diff: String,
    pub green_log: String,
    pub red_log: String,
    pub tools: BTreeMap<String, String>,
    pub cases: BTreeMap<Case, Outcome>,
}

/// Step 1 of prove: the green run on the unmodified target must pass.
pub fn check_green(green: &Verdict) -> Result<(), Refusal> {
    (green.outcome == Outcome::Pass)
        .then_some(())
        .ok_or(Refusal::GreenNotPass(green.outcome))
}

/// Steps 1 and 3 of prove, in order: a red run counts only after a green pass.
pub fn check_runs(predicate: &str, green: &Verdict, red: &Verdict) -> Result<(), Refusal> {
    check_green(green)?;
    check_red(predicate, red)
}

pub fn check_red(predicate: &str, red: &Verdict) -> Result<(), Refusal> {
    if red.outcome != Outcome::Fail {
        return Err(Refusal::RedNotFail);
    }
    let field = red.line.split(' ').nth(3);
    let cause = field.and_then(|f| f.strip_prefix("predicate="));
    (cause == Some(predicate))
        .then_some(())
        .ok_or(Refusal::CauseMismatch)
}

impl Bundle {
    pub fn check_cases(&self) -> Result<(), Refusal> {
        for (case, expected) in EXPECTED {
            let actual = *self.cases.get(&case).ok_or(Refusal::CaseNotProven(case))?;
            if actual != expected {
                return Err(Refusal::CaseOutcome(case, expected, actual));
            }
        }
        Ok(())
    }

    pub fn canonical(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, &self.gate);
        put(&mut out, &self.predicate);
        put(&mut out, &self.contract_commit);
        put(&mut out, &self.script_hash);
        put(&mut out, &self.falsifier_target_hash);
        put(&mut out, &self.falsifier_diff);
        put(&mut out, &self.green_log);
        put(&mut out, &self.red_log);
        out.extend_from_slice(&(self.tools.len() as u64).to_le_bytes());
        for (tool, digest) in &self.tools {
            put(&mut out, tool);
            put(&mut out, digest);
        }
        out.extend_from_slice(&(self.cases.len() as u64).to_le_bytes());
        for (case, outcome) in &self.cases {
            out.extend_from_slice(&[*case as u8, *outcome as u8]);
        }
        out
    }

    pub fn digest(&self) -> String {
        blake3::hash(&self.canonical()).to_hex().to_string()
    }
}

fn put(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u64).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

#[cfg(test)]
#[path = "gate_proof_tests.rs"]
mod tests;
