//! FJ-SERVERLESS-001 W22c: strict-schema (deny_unknown_fields) tests for contract gate types.

use super::*;

#[test]
fn contract_gate_structs_deny_unknown_fields() {
    fn assert_strict<
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    >(
        item: &T,
        extra_key: &str,
    ) {
        let val = serde_json::to_value(item).expect("serialize");
        assert_eq!(
            serde_json::from_value::<T>(val.clone()).expect("roundtrip"),
            *item
        );
        let mut bad = val;
        bad[extra_key] = serde_json::json!(true);
        assert!(serde_json::from_value::<T>(bad)
            .unwrap_err()
            .to_string()
            .contains(extra_key));
    }

    let bindings = GateSummary {
        contract_count: 25,
        stage_bindings: 40,
        covered_stages: 7,
    };
    let mutants = MutantGateSummary {
        total: 10,
        killed: 8,
        unviable: 2,
    };
    assert_strict(
        &ContractBinding {
            id: "C-01".into(),
            stages: vec![EnforcementStage::Build, EnforcementStage::Runtime],
            falsifiers: vec!["skip-signature-compare".into()],
        },
        "extra_binding",
    );
    assert_strict(
        &StageFalsifier {
            stage: EnforcementStage::Canary,
            fixtures: vec!["fx".into()],
            local_command: "cargo test".into(),
        },
        "extra_falsifier",
    );
    assert_strict(
        &MutantReport {
            contract_id: "C-01".into(),
            mutant_name: "m1".into(),
            outcome: MutantOutcome::Killed,
        },
        "extra_mutant",
    );
    assert_strict(&bindings, "extra_summary");
    assert_strict(&mutants, "extra_mutant_summary");
    assert_strict(&FullGateReport { bindings, mutants }, "extra_full");
}
