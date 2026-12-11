//! `gate prove`, slice 1: the proof bundle, its digest and the red-cause check.

use std::collections::BTreeMap;

use crate::core::gate_run::{Outcome, Verdict};

/// The four hermetic cases a proof must carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Case {
    Pass,
    Fail,
    Unmeasured,
    Falsifier,
}

/// Each case and the outcome it must produce. The falsifier is a planted defect, so it must go red.
pub const EXPECTED: [(Case, Outcome); 4] = [
    (Case::Pass, Outcome::Pass),
    (Case::Fail, Outcome::Fail),
    (Case::Unmeasured, Outcome::Unmeasured),
    (Case::Falsifier, Outcome::Fail),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    RedNotFail,
    CauseMismatch,
    CaseNotProven(Case),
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

/// The red run counts only if it failed for `predicate`.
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
        for (case, want) in EXPECTED {
            if self.cases.get(&case) != Some(&want) {
                return Err(Refusal::CaseNotProven(case));
            }
        }
        Ok(())
    }

    /// Strings as a u64 length then their bytes; maps as a u64 count then their entries.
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

    /// BLAKE3 of the canonical encoding, hex.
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
