//! FJ-SERVERLESS-001 W22c: contract stage-binding check and mutants gate (§9).

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// Contract identifier (e.g. `C-01`..`C-25`).
pub type ContractId = String;

/// Enforcement chain stages from FJ-SERVERLESS-001 §9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum EnforcementStage {
    Author = 1,
    Render = 2,
    Build = 3,
    PreApply = 4,
    PostApply = 5,
    Canary = 6,
    Runtime = 7,
}

impl EnforcementStage {
    /// All seven enforcement stages in chain order.
    pub const ALL: [Self; 7] = [
        Self::Author,
        Self::Render,
        Self::Build,
        Self::PreApply,
        Self::PostApply,
        Self::Canary,
        Self::Runtime,
    ];
}

impl fmt::Display for EnforcementStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Author => "1:author",
            Self::Render => "2:render",
            Self::Build => "3:build",
            Self::PreApply => "4:pre_apply",
            Self::PostApply => "5:post_apply",
            Self::Canary => "6:canary",
            Self::Runtime => "7:runtime",
        })
    }
}

/// Binding of a contract ID to its enforcement stages and falsifier fixtures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractBinding {
    pub id: ContractId,
    pub stages: Vec<EnforcementStage>,
    pub falsifiers: Vec<String>,
}

/// Falsifier fixtures and local verification command for an enforcement stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageFalsifier {
    pub stage: EnforcementStage,
    pub fixtures: Vec<String>,
    pub local_command: String,
}

/// Outcome of a single mutation-testing run against contract-bound code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutantOutcome {
    Killed,
    Survived,
    Timeout,
    Unviable,
}

/// One mutant evaluation linked to a contract ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutantReport {
    pub contract_id: ContractId,
    pub mutant_name: String,
    pub outcome: MutantOutcome,
}

/// Typed failure taxonomy for the W22c contract and mutants gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContractGateError {
    UnboundContract(String),
    MissingStageFalsifier(EnforcementStage),
    SurvivingMutant { contract: String, mutant: String },
    DuplicateContract(String),
    EmptyRegistry,
}

impl fmt::Display for ContractGateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnboundContract(id) => write!(f, "contract '{id}' has no stage binding"),
            Self::MissingStageFalsifier(s) => write!(f, "stage {s} has no falsifier fixture"),
            Self::SurvivingMutant { contract, mutant } => {
                write!(f, "surviving mutant '{mutant}' in contract '{contract}'")
            }
            Self::DuplicateContract(id) => write!(f, "duplicate contract id '{id}'"),
            Self::EmptyRegistry => f.write_str("contract or mutant registry is empty"),
        }
    }
}

impl std::error::Error for ContractGateError {}

/// Summary emitted when stage-binding validation passes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateSummary {
    pub contract_count: usize,
    pub stage_bindings: usize,
    pub covered_stages: usize,
}

/// Summary emitted when the mutants gate passes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutantGateSummary {
    pub total: usize,
    pub killed: usize,
    pub timeout: usize,
    pub unviable: usize,
}

/// Combined passing report for both stage bindings and mutation testing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FullGateReport {
    pub bindings: GateSummary,
    pub mutants: MutantGateSummary,
}

/// Canonical FJ-SERVERLESS-001 §9 contract-to-stage matrix (C-01..C-25) and 7 stage falsifiers.
pub fn default_serverless_registry() -> (Vec<ContractBinding>, Vec<StageFalsifier>) {
    use EnforcementStage::{
        Author as A, Build as B, Canary as C, PostApply as Po, Render as R, Runtime as Ru,
    };
    let groups: &[(&[EnforcementStage], &str)] = &[
        (&[B, Ru], "C-01:skip-sig,C-04:drop-dedup,C-05:span-replay,C-15:span-replay,C-18:skip-head"),
        (&[B, C], "C-02:sig-off,C-06:drop-dedup,C-07:sig-off,C-11:canary-7-of-8,C-16:failing-pr,C-19:r01,C-20:r02,C-21:r03,C-22:r04,C-23:r05,C-24:r06"),
        (&[C, Ru], "C-03:span-replay,C-08:span-replay"),
        (&[B, C, Ru], "C-10:off-by-one,C-12:canary-7-of-8,C-14:ff-untested,C-17:skip-head"),
        (&[B, Po], "C-09:oob-wildcard-policy"),
        (&[R, C], "C-13:dropped-catch"),
        (&[A, B, Ru], "C-25:missing-ticket-trailer"),
    ];
    let mut contracts: Vec<ContractBinding> = groups
        .iter()
        .flat_map(|&(stages, csv)| {
            csv.split(',').map(move |item| {
                let (id, f) = item.split_once(':').unwrap_or((item, ""));
                ContractBinding {
                    id: id.into(),
                    stages: stages.to_vec(),
                    falsifiers: vec![f.into()],
                }
            })
        })
        .collect();
    contracts.sort_by(|a, b| a.id.cmp(&b.id));

    let rows = [
        "bad-yaml-per-shape,disagreeing-cargo-lambda-metadata|forjar validate --shapes",
        "wildcard-iam-action,privileged-pod,tag-image,dropped-catch|forjar plan --rendered --provider local --shapes",
        "skip-signature-compare,drop-dedup,off-by-one-cap,ff-untested-commit,skip-head-check|make contracts",
        "plan-removes-dlq,plan-removes-required-check|forjar apply --dry-run",
        "oob-wildcard-policy,app-removed-from-bypass|forjar drift --shapes",
        "signature-check-off,seeded-failing-pr-batch,canary-7-of-8|forjar canary --provider local",
        "violating-span-replay|forjar watch-contracts --from spans.jsonl",
    ];
    let stages = EnforcementStage::ALL
        .into_iter()
        .zip(rows)
        .map(|(stage, row)| {
            let (fix, cmd) = row.split_once('|').unwrap_or((row, ""));
            StageFalsifier {
                stage,
                fixtures: fix.split(',').map(str::to_owned).collect(),
                local_command: cmd.into(),
            }
        })
        .collect();
    (contracts, stages)
}

/// Verify non-empty registry, unique IDs, >=1 stage per contract, and >=1 falsifier per stage 1..=7.
pub fn check_stage_bindings(
    contracts: &[ContractBinding],
    stages: &[StageFalsifier],
) -> Result<GateSummary, Vec<ContractGateError>> {
    let mut errors = Vec::new();
    if contracts.is_empty() {
        errors.push(ContractGateError::EmptyRegistry);
    }
    let (mut seen, mut stage_bindings) = (BTreeSet::new(), 0usize);
    for c in contracts {
        if !seen.insert(c.id.as_str()) {
            errors.push(ContractGateError::DuplicateContract(c.id.clone()));
        }
        if c.stages.is_empty() {
            errors.push(ContractGateError::UnboundContract(c.id.clone()));
        }
        stage_bindings += c.stages.len();
    }
    let covered: BTreeSet<_> = stages
        .iter()
        .filter(|s| !s.fixtures.is_empty())
        .map(|s| s.stage)
        .collect();
    errors.extend(
        EnforcementStage::ALL
            .into_iter()
            .filter(|s| !covered.contains(s))
            .map(ContractGateError::MissingStageFalsifier),
    );
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(GateSummary {
        contract_count: contracts.len(),
        stage_bindings,
        covered_stages: covered.len(),
    })
}

/// Verify mutation-testing reports are non-empty and contain zero surviving mutants.
pub fn check_mutants_gate(
    reports: &[MutantReport],
) -> Result<MutantGateSummary, Vec<ContractGateError>> {
    if reports.is_empty() {
        return Err(vec![ContractGateError::EmptyRegistry]);
    }
    let (mut errors, mut killed, mut timeout, mut unviable) = (Vec::new(), 0, 0, 0);
    for r in reports {
        match r.outcome {
            MutantOutcome::Killed => killed += 1,
            MutantOutcome::Timeout => timeout += 1,
            MutantOutcome::Unviable => unviable += 1,
            MutantOutcome::Survived => errors.push(ContractGateError::SurvivingMutant {
                contract: r.contract_id.clone(),
                mutant: r.mutant_name.clone(),
            }),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(MutantGateSummary {
        total: reports.len(),
        killed,
        timeout,
        unviable,
    })
}

/// Evaluate both the stage-binding check and the mutants gate together.
pub fn evaluate_contract_gate(
    contracts: &[ContractBinding],
    stages: &[StageFalsifier],
    mutants: &[MutantReport],
) -> Result<FullGateReport, Vec<ContractGateError>> {
    match (
        check_stage_bindings(contracts, stages),
        check_mutants_gate(mutants),
    ) {
        (Ok(bindings), Ok(mutants)) => Ok(FullGateReport { bindings, mutants }),
        (Err(mut e1), Err(e2)) => {
            e1.extend(e2);
            Err(e1)
        }
        (Err(e), Ok(_)) | (Ok(_), Err(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::{ContractGateError as E, EnforcementStage as S, MutantOutcome as M, *};

    fn rep(c: &str, m: &str, outcome: M) -> MutantReport {
        MutantReport {
            contract_id: c.into(),
            mutant_name: m.into(),
            outcome,
        }
    }

    #[test]
    fn canonical_registry_and_full_gate_pass() {
        let (c, s) = default_serverless_registry();
        let sum = check_stage_bindings(&c, &s).expect("canonical");
        assert_eq!((sum.contract_count, sum.covered_stages), (25, 7));
        let ok = [
            rep("C-01", "skip_sig", M::Killed),
            rep("C-04", "drop_dedup", M::Timeout),
            rep("C-10", "off_by_one", M::Unviable),
        ];
        let full = evaluate_contract_gate(&c, &s, &ok).expect("full gate");
        assert_eq!((full.mutants.total, full.mutants.killed), (3, 1));
    }

    #[test]
    fn unbound_duplicate_and_missing_stage_fail() {
        let (base_c, base_s) = default_serverless_registry();
        let mut c = base_c.clone();
        c[0].stages.clear();
        let e1 = check_stage_bindings(&c, &base_s).expect_err("unbound");
        assert_eq!(e1, [E::UnboundContract("C-01".into())]);
        assert!(e1[0].to_string().contains("C-01"));
        let mut dup = base_c.clone();
        dup.push(dup[0].clone());
        let e2 = check_stage_bindings(&dup, &base_s).expect_err("dup");
        assert_eq!(e2, [E::DuplicateContract("C-01".into())]);
        let mut s = base_s.clone();
        s.retain(|x| x.stage != S::Canary);
        let e3 = check_stage_bindings(&base_c, &s).expect_err("missing");
        assert_eq!(e3, [E::MissingStageFalsifier(S::Canary)]);
        assert!(e3[0].to_string().contains("6:canary"));
        let mut s_empty = base_s;
        s_empty[0].fixtures.clear();
        let e4 = check_stage_bindings(&base_c, &s_empty).expect_err("empty");
        assert_eq!(e4, [E::MissingStageFalsifier(S::Author)]);
    }

    #[test]
    fn surviving_mutant_empty_inputs_and_serde() {
        let mut r = vec![rep("C-01", "skip_sig", M::Killed)];
        assert_eq!(check_mutants_gate(&r).expect("ok").killed, 1);
        r.push(rep("C-14", "ff_untested", M::Survived));
        let e = check_mutants_gate(&r).expect_err("surviving");
        assert!(matches!(&e[0], E::SurvivingMutant { contract, .. } if contract == "C-14"));
        assert!(e[0].to_string().contains("ff_untested"));
        let (_, s) = default_serverless_registry();
        assert_eq!(check_stage_bindings(&[], &s), Err(vec![E::EmptyRegistry]));
        assert_eq!(check_mutants_gate(&[]), Err(vec![E::EmptyRegistry]));
        let both = evaluate_contract_gate(&[], &s, &[]).expect_err("both");
        assert_eq!(both.len(), 2);
        for stage in S::ALL {
            let j = serde_json::to_string(&stage).expect("ser");
            assert_eq!(serde_json::from_str::<S>(&j).expect("de"), stage);
            assert!(stage.to_string().starts_with(&(stage as u8).to_string()));
        }
    }
}
