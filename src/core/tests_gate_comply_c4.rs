//! Tests for `check_c4_all`: rule C4 over every gate, in gate order (forjar#2026).

use super::gate_comply_c4::{check_c4_all, GateC4};
use super::gate_proof::{Bundle, Current};
use std::collections::BTreeMap;

fn bundle(contract: &str) -> Bundle {
    Bundle {
        gate: "g".into(),
        predicate: "p".into(),
        contract_commit: contract.into(),
        script_hash: "s".into(),
        falsifier_target_hash: "f".into(),
        falsifier_diff: String::new(),
        green_log: String::new(),
        red_log: String::new(),
        tools: BTreeMap::new(),
        cases: BTreeMap::new(),
    }
}

fn now(contract: &str) -> Current {
    Current {
        contract_commit: contract.into(),
        script_hash: "s".into(),
        falsifier_target_hash: "f".into(),
        tools: BTreeMap::new(),
    }
}

#[test]
fn empty_gate_list_gives_an_empty_result() {
    assert!(check_c4_all(&[]).is_empty());
}

#[test]
fn one_result_per_gate_in_gate_order() {
    let (fresh, stale, n) = (bundle("c1"), bundle("old"), now("c1"));
    let gates = [
        GateC4 {
            id: "b",
            proof: Some(&fresh),
            now: &n,
        },
        GateC4 {
            id: "a",
            proof: None,
            now: &n,
        },
        GateC4 {
            id: "c",
            proof: Some(&stale),
            now: &n,
        },
    ];
    let out = check_c4_all(&gates);
    let ids: Vec<&str> = out.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["b", "a", "c"]);
    let ok: Vec<bool> = out.iter().map(|(_, r)| r.is_ok()).collect();
    assert_eq!(ok, [true, false, false]);
}

#[test]
fn contract_edit_with_no_fresh_proof_fails() {
    let old = bundle("old-commit");
    let n = now("new-commit");
    let gates = [GateC4 {
        id: "g",
        proof: Some(&old),
        now: &n,
    }];
    let out = check_c4_all(&gates);
    let err = out[0].1.as_ref().unwrap_err().to_string();
    assert!(err.contains("C4"), "{err}");
    assert!(err.contains("contract_commit"), "{err}");
}

#[test]
fn gate_without_a_proof_fails_and_names_the_missing_proof() {
    let n = now("c1");
    let gates = [GateC4 {
        id: "g",
        proof: None,
        now: &n,
    }];
    let err = check_c4_all(&gates)[0].1.as_ref().unwrap_err().to_string();
    assert!(err.contains("no proof"), "{err}");
}

#[test]
fn fresh_proof_passes() {
    let b = bundle("c1");
    let n = now("c1");
    let gates = [GateC4 {
        id: "g",
        proof: Some(&b),
        now: &n,
    }];
    assert!(check_c4_all(&gates)[0].1.is_ok());
}
