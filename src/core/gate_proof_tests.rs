use super::*;
use crate::core::gate_run::{read_verdict, Outcome};

const RED: &str = "GATE g FAIL predicate=p left=1 op=eq right=2\n";
const OTHER: &str = "GATE g FAIL predicate=other left=1 op=eq right=2\n";
const PREFIX: &str = "GATE g FAIL predicate=p1 left=1 op=eq right=2\n";

fn red(code: Option<i32>, stdout: &str) -> Verdict {
    read_verdict("g", code, stdout.as_bytes())
}

fn tools(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|&(k, v)| (k.into(), v.into())).collect()
}

fn base() -> Bundle {
    Bundle {
        gate: "g".into(),
        predicate: "p".into(),
        contract_commit: "c1".into(),
        script_hash: "s1".into(),
        falsifier_target_hash: "f1".into(),
        falsifier_diff: "d1".into(),
        green_log: "green".into(),
        red_log: "red".into(),
        tools: tools(&[("forjar", "aa"), ("bashrs", "bb")]),
        cases: EXPECTED.into_iter().collect(),
    }
}

#[test]
fn only_a_fail_for_the_named_predicate_counts() {
    assert_eq!(check_red("p", &red(Some(1), RED)), Ok(()));
    assert_eq!(
        check_red("p", &red(Some(1), OTHER)),
        Err(Refusal::CauseMismatch)
    );
    assert_eq!(
        check_red("p", &red(Some(1), PREFIX)),
        Err(Refusal::CauseMismatch)
    );
}

#[test]
fn a_typo_a_missing_tool_or_a_green_run_does_not_count() {
    let typo = red(Some(127), "");
    let missing = red(Some(1), "bash: bashrs: command not found\n");
    let green = red(Some(0), "GATE g PASS predicate=p left=1 op=eq right=1\n");
    for v in [typo, missing, green] {
        assert_eq!(check_red("p", &v), Err(Refusal::RedNotFail));
    }
}

#[test]
fn every_case_must_be_present_with_its_expected_outcome() {
    assert_eq!(base().check_cases(), Ok(()));
    for (case, _) in EXPECTED {
        let mut b = base();
        b.cases.remove(&case);
        assert_eq!(b.check_cases(), Err(Refusal::CaseNotProven(case)));
    }
    let mut b = base();
    b.cases.insert(Case::Falsifier, Outcome::Pass);
    assert_eq!(
        b.check_cases(),
        Err(Refusal::CaseNotProven(Case::Falsifier))
    );
}

#[test]
fn a_changed_byte_in_any_field_changes_the_digest() {
    let before = base().digest();
    let mutations: [fn(&mut Bundle); 12] = [
        |b| b.gate.push('x'),
        |b| b.predicate.push('x'),
        |b| b.contract_commit.push('x'),
        |b| b.script_hash.push('x'),
        |b| b.falsifier_target_hash.push('x'),
        |b| b.falsifier_diff.push('x'),
        |b| b.green_log.push('x'),
        |b| b.red_log.push('x'),
        |b| _ = b.tools.insert("zzz".into(), "1".into()),
        |b| _ = b.tools.insert("forjar".into(), "ab".into()),
        |b| _ = b.cases.insert(Case::Pass, Outcome::Fail),
        |b| _ = b.cases.remove(&Case::Falsifier),
    ];
    for mutate in mutations {
        let mut b = base();
        mutate(&mut b);
        assert_ne!(b.digest(), before);
    }
}

#[test]
fn a_moved_boundary_changes_the_digest() {
    let (mut a, mut b) = (base(), base());
    (a.gate, a.predicate) = ("ab".into(), "c".into());
    (b.gate, b.predicate) = ("a".into(), "bc".into());
    assert_ne!(a.digest(), b.digest());
}

#[test]
fn the_encoding_is_deterministic() {
    let mut b = base();
    b.tools = tools(&[("bashrs", "bb"), ("forjar", "aa")]);
    assert_eq!(base().canonical(), b.canonical());
    assert_eq!(base().digest(), b.digest());
}
