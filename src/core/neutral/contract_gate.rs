//! FJ-SERVERLESS-001 W22c: contract stage-binding check and mutants gate (§9).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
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
#[serde(rename_all = "snake_case")]
pub enum ContractGateError {
    EmptyContractRegistry,
    EmptyMutantReport,
    DuplicateContract(String),
    UnboundContract(String),
    EmptyFalsifier(String),
    UnmatchedFalsifier(String, String),
    MissingStageFalsifier(EnforcementStage),
    MutantFailed {
        contract: String,
        mutant: String,
        outcome: MutantOutcome,
    },
    NoKilledMutants,
    UnknownMutantContract(String),
}

impl fmt::Display for ContractGateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyContractRegistry => f.write_str("contract registry is empty"),
            Self::EmptyMutantReport => f.write_str("mutant report is empty"),
            Self::DuplicateContract(id) => write!(f, "duplicate contract id '{id}'"),
            Self::UnboundContract(id) => write!(f, "contract '{id}' has no stage binding"),
            Self::EmptyFalsifier(id) => write!(f, "contract '{id}' has blank falsifier"),
            Self::UnmatchedFalsifier(c, x) => write!(f, "contract '{c}' falsifier '{x}' unmatched"),
            Self::MissingStageFalsifier(s) => write!(f, "stage {s} has no valid falsifier"),
            Self::MutantFailed {
                contract,
                mutant,
                outcome,
            } => {
                write!(
                    f,
                    "mutant '{mutant}' ({outcome:?}) failed in contract '{contract}'"
                )
            }
            Self::NoKilledMutants => f.write_str("mutants gate requires >= 1 killed mutant"),
            Self::UnknownMutantContract(id) => write!(f, "unknown mutant contract '{id}'"),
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
        Author as A, Build as B, Canary as C, PostApply as Po, PreApply as Pr, Render as R,
        Runtime as Ru,
    };
    let specs: &[(&str, &[EnforcementStage], &str)] = &[
        ("C-01", &[B, Ru], "skip-signature-compare"),
        ("C-02", &[B, C], "signature-check-off"),
        ("C-03", &[C, Ru], "violating-span-replay"),
        ("C-04", &[B, Ru], "drop-dedup"),
        ("C-05", &[B, Ru], "violating-span-replay"),
        ("C-06", &[B, C], "drop-dedup"),
        ("C-07", &[B, C], "signature-check-off"),
        ("C-08", &[C, Ru], "violating-span-replay"),
        ("C-09", &[B, Po], "oob-wildcard-policy"),
        ("C-10", &[B, C, Ru], "off-by-one-cap"),
        ("C-11", &[B, C], "canary-7-of-8"),
        ("C-12", &[B, C, Ru], "canary-7-of-8"),
        ("C-13", &[R, C], "dropped-catch"),
        ("C-14", &[B, C, Ru], "ff-untested-commit"),
        ("C-15", &[B, Ru], "violating-span-replay"),
        ("C-16", &[B, C], "seeded-failing-pr-batch"),
        ("C-17", &[B, C, Ru], "skip-head-check"),
        ("C-18", &[B, Ru], "skip-head-check"),
        ("C-19", &[B, C], "r01-chunk-key-missing-sha"),
        ("C-20", &[B, C], "r02-ack-below-3x-p99"),
        ("C-21", &[B, C], "r03-gpu-order-missing"),
        ("C-22", &[B, C], "r04-cpu-slots-over-cap"),
        ("C-23", &[B, C], "r05-assemble-reencode"),
        ("C-24", &[B, C], "r06-lease-overlap"),
        ("C-25", &[A, B, Ru], "missing-ticket-trailer"),
    ];
    let stage_rows: [(EnforcementStage, &str, &str); 7] = [
        (A, "bad-yaml-per-shape,disagreeing-cargo-lambda-metadata,missing-ticket-trailer", "forjar validate --shapes"),
        (R, "wildcard-iam-action,privileged-pod,tag-image,dropped-catch", "forjar plan --rendered --provider local --shapes"),
        (B, "skip-signature-compare,drop-dedup,off-by-one-cap,ff-untested-commit,skip-head-check,r01-chunk-key-missing-sha,r02-ack-below-3x-p99,r03-gpu-order-missing,r04-cpu-slots-over-cap,r05-assemble-reencode,r06-lease-overlap", "make contracts"),
        (Pr, "plan-removes-dlq,plan-removes-required-check", "forjar apply --dry-run"),
        (Po, "oob-wildcard-policy,app-removed-from-bypass", "forjar drift --shapes"),
        (C, "signature-check-off,seeded-failing-pr-batch,canary-7-of-8", "forjar canary --provider local"),
        (Ru, "violating-span-replay", "forjar watch-contracts --from spans.jsonl"),
    ];
    let contracts = specs
        .iter()
        .map(|&(id, stages, f)| ContractBinding {
            id: id.into(),
            stages: stages.to_vec(),
            falsifiers: vec![f.into()],
        })
        .collect();
    let stages = stage_rows
        .into_iter()
        .map(|(stage, fix, cmd)| StageFalsifier {
            stage,
            fixtures: fix.split(',').map(str::to_owned).collect(),
            local_command: cmd.into(),
        })
        .collect();
    (contracts, stages)
}

fn build_stage_fixture_map(
    stages: &[StageFalsifier],
) -> (
    BTreeMap<EnforcementStage, BTreeSet<&str>>,
    BTreeSet<EnforcementStage>,
) {
    let (mut map, mut covered) = (BTreeMap::<_, BTreeSet<&str>>::new(), BTreeSet::new());
    for s in stages {
        let valid: BTreeSet<&str> = s
            .fixtures
            .iter()
            .map(String::as_str)
            .filter(|f| !f.trim().is_empty())
            .collect();
        if !valid.is_empty() && !s.local_command.trim().is_empty() {
            covered.insert(s.stage);
            map.entry(s.stage).or_default().extend(valid);
        }
    }
    (map, covered)
}

fn validate_contract(
    c: &ContractBinding,
    stage_map: &BTreeMap<EnforcementStage, BTreeSet<&str>>,
    seen: &mut BTreeSet<String>,
    errors: &mut Vec<ContractGateError>,
) -> usize {
    if !seen.insert(c.id.clone()) {
        errors.push(ContractGateError::DuplicateContract(c.id.clone()));
    }
    let unique: BTreeSet<_> = c.stages.iter().copied().collect();
    if c.id.trim().is_empty() || unique.is_empty() {
        errors.push(ContractGateError::UnboundContract(c.id.clone()));
    }
    if c.falsifiers.is_empty() || c.falsifiers.iter().any(|f| f.trim().is_empty()) {
        errors.push(ContractGateError::EmptyFalsifier(c.id.clone()));
    } else if !unique.is_empty() {
        for f in &c.falsifiers {
            if !unique.iter().any(|st| {
                stage_map
                    .get(st)
                    .is_some_and(|set| set.contains(f.as_str()))
            }) {
                errors.push(ContractGateError::UnmatchedFalsifier(
                    c.id.clone(),
                    f.clone(),
                ));
            }
        }
    }
    unique.len()
}

/// Verify non-empty registry, unique IDs, stage coverage, and contract-to-stage falsifier binding.
pub fn check_stage_bindings(
    contracts: &[ContractBinding],
    stages: &[StageFalsifier],
) -> Result<GateSummary, Vec<ContractGateError>> {
    let mut errors = Vec::new();
    if contracts.is_empty() {
        errors.push(ContractGateError::EmptyContractRegistry);
    }
    let (stage_map, covered) = build_stage_fixture_map(stages);
    errors.extend(
        EnforcementStage::ALL
            .into_iter()
            .filter(|s| !covered.contains(s))
            .map(ContractGateError::MissingStageFalsifier),
    );
    let (mut seen, mut stage_bindings) = (BTreeSet::new(), 0usize);
    for c in contracts {
        stage_bindings += validate_contract(c, &stage_map, &mut seen, &mut errors);
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(GateSummary {
        contract_count: contracts.len(),
        stage_bindings,
        covered_stages: covered.len(),
    })
}

/// Verify mutation reports are non-empty, kill >= 1 mutant, and have zero survived/timed-out mutants.
pub fn check_mutants_gate(
    reports: &[MutantReport],
) -> Result<MutantGateSummary, Vec<ContractGateError>> {
    if reports.is_empty() {
        return Err(vec![ContractGateError::EmptyMutantReport]);
    }
    let (mut errors, mut killed, mut unviable) = (Vec::new(), 0, 0);
    for r in reports {
        match r.outcome {
            MutantOutcome::Killed => killed += 1,
            MutantOutcome::Unviable => unviable += 1,
            outcome @ (MutantOutcome::Survived | MutantOutcome::Timeout) => {
                errors.push(ContractGateError::MutantFailed {
                    contract: r.contract_id.clone(),
                    mutant: r.mutant_name.clone(),
                    outcome,
                });
            }
        }
    }
    if errors.is_empty() && killed == 0 {
        errors.push(ContractGateError::NoKilledMutants);
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(MutantGateSummary {
        total: reports.len(),
        killed,
        unviable,
    })
}

/// Evaluate stage bindings, mutant outcomes, and mutant-to-contract linkage together.
pub fn evaluate_contract_gate(
    contracts: &[ContractBinding],
    stages: &[StageFalsifier],
    mutants: &[MutantReport],
) -> Result<FullGateReport, Vec<ContractGateError>> {
    let known: BTreeSet<&str> = contracts.iter().map(|c| c.id.as_str()).collect();
    let mut errors = Vec::new();
    let bindings = check_stage_bindings(contracts, stages)
        .map_err(|e| errors.extend(e))
        .ok();
    let mutant_sum = check_mutants_gate(mutants)
        .map_err(|e| errors.extend(e))
        .ok();
    errors.extend(
        mutants
            .iter()
            .filter(|m| !known.contains(m.contract_id.as_str()))
            .map(|m| ContractGateError::UnknownMutantContract(m.contract_id.clone())),
    );
    match (bindings, mutant_sum, errors.is_empty()) {
        (Some(bindings), Some(mutants), true) => Ok(FullGateReport { bindings, mutants }),
        _ => Err(errors),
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
        assert_eq!(
            (sum.contract_count, sum.stage_bindings, sum.covered_stages),
            (25, 55, 7)
        );
        assert_eq!((c[0].id.as_str(), c[24].id.as_str()), ("C-01", "C-25"));
        let ok = [
            rep("C-01", "skip_sig", M::Killed),
            rep("C-10", "off_by_one", M::Unviable),
        ];
        let full = evaluate_contract_gate(&c, &s, &ok).expect("full");
        assert_eq!(
            (
                full.mutants.total,
                full.mutants.killed,
                full.mutants.unviable
            ),
            (2, 1, 1)
        );
    }

    #[test]
    fn stage_binding_and_falsifier_errors() {
        let (bc, bs) = default_serverless_registry();
        let (mut ub, mut dup, mut bf, mut mis) = (bc.clone(), bc.clone(), bc.clone(), bc.clone());
        ub[0].stages.clear();
        dup.push(dup[0].clone());
        bf[0].falsifiers = vec!["".into()];
        mis[0].falsifiers = vec!["nonexistent".into()];
        assert_eq!(
            check_stage_bindings(&ub, &bs),
            Err(vec![E::UnboundContract("C-01".into())])
        );
        assert_eq!(
            check_stage_bindings(&dup, &bs),
            Err(vec![E::DuplicateContract("C-01".into())])
        );
        assert_eq!(
            check_stage_bindings(&bf, &bs),
            Err(vec![E::EmptyFalsifier("C-01".into())])
        );
        assert_eq!(
            check_stage_bindings(&mis, &bs),
            Err(vec![E::UnmatchedFalsifier(
                "C-01".into(),
                "nonexistent".into()
            )])
        );
        let mut nc = bs;
        nc[3].local_command.clear();
        assert_eq!(
            check_stage_bindings(&bc, &nc),
            Err(vec![E::MissingStageFalsifier(S::PreApply)])
        );
    }

    #[test]
    fn mutants_gate_arms_and_display() {
        let (c, s) = default_serverless_registry();
        assert_eq!(check_mutants_gate(&[]), Err(vec![E::EmptyMutantReport]));
        assert_eq!(
            check_mutants_gate(&[rep("C-01", "u", M::Unviable)]),
            Err(vec![E::NoKilledMutants])
        );
        let bad = [rep("C-14", "ff", M::Survived), rep("C-04", "t", M::Timeout)];
        assert_eq!(check_mutants_gate(&bad).expect_err("bad").len(), 2);
        let ok = [rep("C-01", "skip_sig", M::Killed)];
        assert_eq!(
            evaluate_contract_gate(&[], &s, &ok).expect_err("eo").len(),
            2
        );
        assert_eq!(
            evaluate_contract_gate(&c, &s, &[]),
            Err(vec![E::EmptyMutantReport])
        );
        assert_eq!(
            evaluate_contract_gate(&[], &s, &[]).expect_err("ee").len(),
            2
        );
        assert_eq!(
            evaluate_contract_gate(&c, &s, &[rep("C-99", "m", M::Killed)]),
            Err(vec![E::UnknownMutantContract("C-99".into())])
        );
        let errs = [
            E::EmptyContractRegistry,
            E::EmptyMutantReport,
            E::DuplicateContract("C-01".into()),
            E::UnboundContract("C-01".into()),
            E::EmptyFalsifier("C-01".into()),
            E::UnmatchedFalsifier("C-01".into(), "x".into()),
            E::MissingStageFalsifier(S::Canary),
            E::MutantFailed {
                contract: "C-01".into(),
                mutant: "m".into(),
                outcome: M::Survived,
            },
            E::NoKilledMutants,
            E::UnknownMutantContract("C-99".into()),
        ];
        assert!(errs.iter().all(|e| !e.to_string().is_empty()));
        let names = [
            "1:author",
            "2:render",
            "3:build",
            "4:pre_apply",
            "5:post_apply",
            "6:canary",
            "7:runtime",
        ];
        for (st, exp) in S::ALL.into_iter().zip(names) {
            assert_eq!(st.to_string(), exp);
            let j = serde_json::to_string(&st).expect("ser");
            assert_eq!(serde_json::from_str::<S>(&j).expect("de"), st);
        }
    }
}
