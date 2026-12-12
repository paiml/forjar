use super::*;
use crate::core::gate_run::{read_verdict, Outcome};

const RED: &str = "GATE g FAIL predicate=p left=1 op=eq right=2\n";
const OTHER: &str = "GATE g FAIL predicate=other left=1 op=eq right=2\n";
/// Literal (case, expected, flipped) rows: never derived from EXPECTED or base().
const PINNED: [(Case, Outcome, Outcome); 4] = [
    (Case::Pass, Outcome::Pass, Outcome::Fail),
    (Case::Fail, Outcome::Fail, Outcome::Pass),
    (Case::Unmeasured, Outcome::Unmeasured, Outcome::Pass),
    (Case::Falsifier, Outcome::Fail, Outcome::Unmeasured),
];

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
        cases: PINNED.map(|(c, o, _)| (c, o)).into_iter().collect(),
    }
}

#[test]
fn bundle_round_trips_through_json_with_the_same_digest() {
    let b = base();
    let back: Bundle = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
    assert_eq!(back, b);
    assert_eq!(back.digest(), b.digest());
}

#[test]
fn only_a_fail_for_the_named_predicate_counts() {
    assert_eq!(check_red("p", &red(Some(1), RED)), Ok(()));
    let other = red(Some(1), OTHER);
    assert_eq!(check_red("p", &other), Err(Refusal::CauseMismatch));
    let prefix = red(Some(1), "GATE g FAIL predicate=p1 left=1 op=eq right=2\n");
    assert_eq!(check_red("p", &prefix), Err(Refusal::CauseMismatch));
    let typo = red(Some(127), "");
    let missing = red(Some(1), "bash: bashrs: command not found\n");
    let green = red(Some(0), "GATE g PASS predicate=p left=1 op=eq right=1\n");
    for v in [typo, missing, green] {
        assert_eq!(check_red("p", &v), Err(Refusal::RedNotFail));
    }
}

#[test]
fn no_green_pass_means_no_proof_run() {
    let pass = red(Some(0), "GATE g PASS predicate=p left=1 op=eq right=1\n");
    assert_eq!(check_green(&pass), Ok(()));
    let fail = red(Some(1), RED);
    let typo = red(Some(127), "");
    assert_eq!(
        check_green(&fail),
        Err(Refusal::GreenNotPass(Outcome::Fail))
    );
    assert_eq!(
        check_green(&typo),
        Err(Refusal::GreenNotPass(Outcome::Unmeasured))
    );
}

#[test]
fn a_red_run_counts_only_after_a_green_pass() {
    let pass = red(Some(0), "GATE g PASS predicate=p left=1 op=eq right=1\n");
    assert_eq!(check_runs("p", &pass, &red(Some(1), RED)), Ok(()));
    let other = red(Some(1), OTHER);
    assert_eq!(check_runs("p", &pass, &other), Err(Refusal::CauseMismatch));
    let fail = red(Some(1), RED);
    let refused = Err(Refusal::GreenNotPass(Outcome::Fail));
    assert_eq!(check_runs("p", &fail, &red(Some(1), RED)), refused);
}

#[test]
fn a_non_pass_green_is_refused_before_a_wrong_cause_red_is_judged() {
    let other = red(Some(1), OTHER);
    let fail = red(Some(1), RED);
    let refused = Err(Refusal::GreenNotPass(Outcome::Fail));
    assert_eq!(check_runs("p", &fail, &other), refused);
    let typo = red(Some(127), "");
    let unmeasured = Err(Refusal::GreenNotPass(Outcome::Unmeasured));
    assert_eq!(check_runs("p", &typo, &other), unmeasured);
}

#[test]
fn every_case_is_pinned_and_each_flip_is_refused() {
    assert_eq!(EXPECTED, PINNED.map(|(c, o, _)| (c, o)));
    assert_eq!(base().check_cases(), Ok(()));
    for (case, expected, actual) in PINNED {
        let mut gone = base();
        gone.cases.remove(&case);
        assert_eq!(gone.check_cases(), Err(Refusal::CaseNotProven(case)));
        let mut flipped = base();
        flipped.cases.insert(case, actual);
        let refused = Err(Refusal::CaseOutcome(case, expected, actual));
        assert_eq!(flipped.check_cases(), refused);
    }
}

#[test]
fn a_changed_byte_or_a_moved_boundary_changes_the_digest() {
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

fn current() -> Current {
    Current {
        contract_commit: "c1".into(),
        script_hash: "s1".into(),
        falsifier_target_hash: "f1".into(),
        tools: tools(&[("forjar", "aa"), ("bashrs", "bb")]),
    }
}

#[test]
fn matching_hashes_are_fresh() {
    assert_eq!(check_fresh(&base(), &current()), Ok(()));
}

#[test]
fn a_stale_hash_field_is_named_in_check_order() {
    let field = |edit: fn(&mut Current)| {
        let mut c = current();
        edit(&mut c);
        check_fresh(&base(), &c)
    };
    let contract = Err(Stale::Field("contract_commit"));
    assert_eq!(field(|c| c.contract_commit = "c2".into()), contract);
    let script = Err(Stale::Field("script_hash"));
    assert_eq!(field(|c| c.script_hash = "s2".into()), script);
    let target = Err(Stale::Field("falsifier_target_hash"));
    assert_eq!(field(|c| c.falsifier_target_hash = "f2".into()), target);
    let both = field(|c| {
        c.contract_commit = "c2".into();
        c.script_hash = "s2".into();
    });
    assert_eq!(both, contract);
}

#[test]
fn a_tool_missing_on_either_side_or_with_another_digest_is_stale() {
    let tool = |edit: fn(&mut Current)| {
        let mut c = current();
        edit(&mut c);
        check_fresh(&base(), &c)
    };
    let bashrs = Err(Stale::Tool("bashrs".into()));
    let digest = tool(|c| _ = c.tools.insert("bashrs".into(), "zz".into()));
    assert_eq!(digest, bashrs);
    assert_eq!(tool(|c| _ = c.tools.remove("bashrs")), bashrs);
    let zlint = Err(Stale::Tool("zlint".into()));
    let extra = tool(|c| _ = c.tools.insert("zlint".into(), "1".into()));
    assert_eq!(extra, zlint);
    let both = tool(|c| {
        c.tools.insert("forjar".into(), "zz".into());
        c.tools.insert("bashrs".into(), "zz".into());
    });
    assert_eq!(both, bashrs);
}

fn c4_stale(edit: fn(&mut Current)) -> String {
    let mut c = current();
    edit(&mut c);
    check_c4(Some(&base()), &c).unwrap_err().into_message()
}

#[test]
fn check_c4_a_fresh_proof_passes() {
    assert_eq!(check_c4(Some(&base()), &current()), Ok(()));
}

#[test]
fn check_c4_no_proof_is_refused() {
    let err = check_c4(None, &current()).unwrap_err();
    assert!(err.message().starts_with("C4: no proof"));
}

#[test]
fn check_c4_a_moved_contract_commit_names_the_field() {
    let msg = c4_stale(|c| c.contract_commit = "c2".into());
    assert_eq!(msg, "C4: proof is stale: contract_commit changed");
}

#[test]
fn check_c4_a_moved_falsifier_target_names_the_field() {
    let msg = c4_stale(|c| c.falsifier_target_hash = "f2".into());
    assert_eq!(msg, "C4: proof is stale: falsifier_target_hash changed");
}

#[test]
fn check_c4_a_changed_tool_digest_names_the_tool() {
    let msg = c4_stale(|c| _ = c.tools.insert("bashrs".into(), "zz".into()));
    assert_eq!(msg, "C4: proof is stale: tool bashrs changed");
}

fn tool_set(keys: &[&str]) -> BTreeMap<String, String> {
    keys.iter().map(|&k| (k.into(), "d".into())).collect()
}

/// The refusal message for a bundle holding `keys`, or `None` when the tool set passes.
fn tool_gap(keys: &[&str], measured: &[&str]) -> Option<String> {
    check_tool_set(&tool_set(keys), measured)
        .err()
        .map(|e| e.into_message())
}

#[test]
fn check_tool_set_the_core_three_pass_with_nothing_measured() {
    assert_eq!(tool_gap(&["forjar", "bashrs", "pv"], &[]), None);
}

#[test]
fn check_tool_set_a_measured_tool_with_a_digest_passes() {
    assert_eq!(
        tool_gap(&["forjar", "bashrs", "pv", "make"], &["make"]),
        None
    );
}

#[test]
fn check_tool_set_a_missing_pv_is_named() {
    let msg = tool_gap(&["forjar", "bashrs"], &[]);
    assert_eq!(msg, Some("proof bundle has no digest for tool pv".into()));
}

#[test]
fn check_tool_set_a_missing_measured_tool_is_named() {
    let msg = tool_gap(&["forjar", "bashrs", "pv"], &["make"]);
    assert_eq!(msg, Some("proof bundle has no digest for tool make".into()));
}

#[test]
fn check_tool_set_the_first_measured_gap_wins() {
    let msg = tool_gap(&["forjar", "bashrs", "pv"], &["make", "gcc"]);
    assert_eq!(msg, Some("proof bundle has no digest for tool make".into()));
}

#[test]
fn check_tool_set_extra_digests_are_allowed() {
    assert_eq!(tool_gap(&["forjar", "bashrs", "pv", "zz"], &[]), None);
}

/// The refusal message for `bundle` checked against `expected`, or `None` when it is accepted.
/// The digest is the bundle's own unless `digest` overrides it.
fn bundle_gap(gate: &str, expected: &str, digest: Option<&str>) -> Option<String> {
    let bundle = Bundle {
        gate: gate.into(),
        ..base()
    };
    let own = bundle.digest();
    check_bundle_digest(&bundle, digest.unwrap_or(own.as_str()), expected)
        .err()
        .map(|e| e.into_message())
}

#[test]
fn bundle_for_the_expected_gate_with_its_digest_is_accepted() {
    assert_eq!(bundle_gap("g", "g", None), None);
}

#[test]
fn bundle_for_another_gate_is_refused_even_when_self_consistent() {
    let msg = bundle_gap("g2", "g1", None).unwrap();
    assert!(msg.contains("g2") && msg.contains("g1"), "{msg}");
}

#[test]
fn bundle_with_an_empty_gate_id_is_refused() {
    let msg = bundle_gap("", "g", None).unwrap();
    assert!(msg.contains("empty"), "{msg}");
}

#[test]
fn an_empty_expected_gate_id_is_refused() {
    let msg = bundle_gap("g", "", None).unwrap();
    assert!(msg.contains("empty"), "{msg}");
}

#[test]
fn gate_ids_differing_in_case_or_whitespace_are_refused() {
    for gate in ["G", "g ", " g"] {
        let msg = bundle_gap(gate, "g", None).unwrap();
        assert!(msg.contains(gate), "{msg}");
    }
}

#[test]
fn a_wrong_digest_is_refused_for_the_matching_gate() {
    assert!(bundle_gap("g", "g", Some("0")).is_some());
}

#[test]
fn a_green_run_that_is_not_pass_names_the_green_run_and_unmeasured() {
    let msg = Refusal::GreenNotPass(Outcome::Unmeasured).to_string();
    assert!(msg.contains("green") && msg.contains("UNMEASURED"), "{msg}");
    let says_red = msg
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| word.eq_ignore_ascii_case("red"));
    assert!(!says_red, "{msg}");
}

#[test]
fn a_red_run_that_does_not_fail_says_it_must_fail() {
    let msg = Refusal::RedNotFail.to_string();
    assert!(msg.contains("red run must FAIL"), "{msg}");
}

#[test]
fn a_cause_mismatch_names_the_required_predicate_cause() {
    let msg = Refusal::CauseMismatch.to_string();
    assert!(msg.contains("predicate="), "{msg}");
}

#[test]
fn a_falsifier_case_that_is_not_proven_is_named() {
    let msg = Refusal::CaseNotProven(Case::Falsifier).to_string();
    assert!(
        msg.contains("falsifier") && msg.contains("not proven"),
        "{msg}"
    );
}

#[test]
fn a_flipped_pass_case_names_the_expected_and_actual_outcome() {
    let msg = Refusal::CaseOutcome(Case::Pass, Outcome::Pass, Outcome::Fail).to_string();
    assert!(msg.contains("pass case"), "{msg}");
    assert!(
        msg.contains("expected PASS") && msg.contains("got FAIL"),
        "{msg}"
    );
}
