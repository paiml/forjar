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
    let ok: Vec<_> = c
        .iter()
        .filter(|b| b.stages.contains(&S::Build))
        .map(|b| rep(&b.id, "seeded_mutant", M::Killed))
        .chain([rep("C-10", "off_by_one", M::Unviable)])
        .collect();
    let full = evaluate_contract_gate(&c, &s, &ok).expect("full");
    assert_eq!(
        (
            full.mutants.total,
            full.mutants.killed,
            full.mutants.unviable
        ),
        (23, 22, 1)
    );
    let partial =
        evaluate_contract_gate(&c, &s, &[rep("C-01", "m", M::Killed)]).expect_err("uncovered");
    assert!(partial
        .iter()
        .any(|e| matches!(e, E::UncoveredContract(id) if id == "C-02")));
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
    assert!(
        evaluate_contract_gate(&c, &s, &[rep("C-99", "m", M::Killed)])
            .expect_err("unknown")
            .iter()
            .any(|e| e == &E::UnknownMutantContract("C-99".into()))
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
        E::UncoveredContract("C-02".into()),
    ];
    assert!(errs.iter().all(|e| !e.to_string().is_empty()));
    let names = "1:author,2:render,3:build,4:pre_apply,5:post_apply,6:canary,7:runtime";
    for (st, exp) in S::ALL.into_iter().zip(names.split(',')) {
        assert_eq!(st.to_string(), exp);
        assert_eq!(
            serde_json::from_str::<S>(&serde_json::to_string(&st).expect("s")).expect("d"),
            st
        );
    }
}
