use std::collections::BTreeMap;
use std::fmt;

use crate::core::error::ForjarError;
use crate::core::gate_run::{Outcome, Verdict};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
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

fn outcome_word(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Pass => "PASS",
        Outcome::Fail => "FAIL",
        Outcome::Unmeasured => "UNMEASURED",
    }
}

fn case_word(case: Case) -> &'static str {
    match case {
        Case::Pass => "pass",
        Case::Fail => "fail",
        Case::Unmeasured => "unmeasured",
        Case::Falsifier => "falsifier",
    }
}

/// One message per refusal, naming the step it failed.
impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Refusal::GreenNotPass(outcome) => {
                write!(f, "green run must PASS, got {}", outcome_word(outcome))
            }
            Refusal::RedNotFail => write!(f, "red run must FAIL for the named predicate"),
            Refusal::CauseMismatch => {
                write!(f, "red run FAIL line must carry the cause predicate=<name>")
            }
            Refusal::CaseNotProven(case) => write!(f, "{} case is not proven", case_word(case)),
            Refusal::CaseOutcome(case, expected, actual) => write!(
                f,
                "{} case: expected {}, got {}",
                case_word(case),
                outcome_word(expected),
                outcome_word(actual)
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

/// The current hashes and tool digests that a bundle must match to be fresh.
pub struct Current {
    pub contract_commit: String,
    pub script_hash: String,
    pub falsifier_target_hash: String,
    pub tools: BTreeMap<String, String>,
}

/// Why a bundle is stale: a named hash field, or a tool missing on either side or with a different digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stale {
    Field(&'static str),
    Tool(String),
}

/// Freshness: the bundle's hashes must equal the current ones. Fields are checked first, then tools
/// over the union of both key sets in ascending key order; the first mismatch is returned.
pub fn check_fresh(bundle: &Bundle, now: &Current) -> Result<(), Stale> {
    if bundle.contract_commit != now.contract_commit {
        return Err(Stale::Field("contract_commit"));
    }
    if bundle.script_hash != now.script_hash {
        return Err(Stale::Field("script_hash"));
    }
    if bundle.falsifier_target_hash != now.falsifier_target_hash {
        return Err(Stale::Field("falsifier_target_hash"));
    }
    let mut names: Vec<&String> = bundle.tools.keys().chain(now.tools.keys()).collect();
    names.sort();
    names.dedup();
    for name in names {
        if bundle.tools.get(name) != now.tools.get(name) {
            return Err(Stale::Tool(name.clone()));
        }
    }
    Ok(())
}

/// C4: a gate contract has a proof, and that proof is fresh. `None` means no
/// proof exists; a stale proof names the hash field or the tool that moved.
pub fn check_c4(proof: Option<&Bundle>, now: &Current) -> Result<(), ForjarError> {
    let Some(bundle) = proof else {
        return Err(ForjarError::validation(
            "C4: no proof for this gate contract",
        ));
    };
    check_fresh(bundle, now).map_err(|stale| match stale {
        Stale::Field(f) => ForjarError::validation(format!("C4: proof is stale: {f} changed")),
        Stale::Tool(t) => ForjarError::validation(format!("C4: proof is stale: tool {t} changed")),
    })
}

/// Gate binding: a bundle is accepted only for the gate it was made for, and only with its own
/// digest. Ids compare exactly (no trimming or case folding); an empty id is refused.
pub fn check_bundle_digest(
    bundle: &Bundle,
    digest: &str,
    expected_gate: &str,
) -> Result<(), ForjarError> {
    if bundle.gate.is_empty() {
        return Err(ForjarError::validation("proof bundle gate id is empty"));
    }
    if expected_gate.is_empty() {
        return Err(ForjarError::validation("expected gate id is empty"));
    }
    if bundle.gate != expected_gate {
        return Err(ForjarError::validation(format!(
            "proof bundle is for gate {}, expected gate {}",
            bundle.gate, expected_gate
        )));
    }
    if bundle.digest() != digest {
        return Err(ForjarError::validation(
            "proof bundle digest does not match",
        ));
    }
    Ok(())
}

/// Tool coverage of a proof bundle: the measured tools in order, then forjar, bashrs and pv, must
/// each have a digest. Presence only; extra digests are allowed. The first absent name is refused.
pub fn check_tool_set(
    tools: &BTreeMap<String, String>,
    measured: &[&str],
) -> Result<(), ForjarError> {
    for name in measured.iter().copied().chain(["forjar", "bashrs", "pv"]) {
        if !tools.contains_key(name) {
            return Err(ForjarError::validation(format!(
                "proof bundle has no digest for tool {name}"
            )));
        }
    }
    Ok(())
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
