//! Tests for the pure gate scorer (forjar#1924 slice 1).

use super::gate_score::{
    falsifier_strength_credit, mutation_kill_credit, rate_credit, repo_total, run_time_credit,
    score, GateInputs, GateScore, Input, RecordedGate, INPUTS,
};

fn all(c: Option<u32>) -> GateInputs {
    GateInputs {
        mutation_kill: c,
        falsifier_strength: c,
        flake_credit: c,
        unmeasured_credit: c,
        run_time_credit: c,
    }
}

fn with(mut g: GateInputs, input: Input, c: Option<u32>) -> GateInputs {
    match input {
        Input::MutationKill => g.mutation_kill = c,
        Input::FalsifierStrength => g.falsifier_strength = c,
        Input::FlakeCredit => g.flake_credit = c,
        Input::UnmeasuredCredit => g.unmeasured_credit = c,
        Input::RunTimeCredit => g.run_time_credit = c,
    }
    g
}

/// Row `input` is (measured, value); every other row is measured at `other`.
fn check_rows(g: &GateScore, input: Input, measured: bool, value: u32, other: u32) {
    for (r, i) in g.inputs.iter().zip(INPUTS) {
        let (m, v) = if i == input {
            (measured, value)
        } else {
            (true, other)
        };
        assert_eq!(
            (r.input, r.weight, r.measured, r.value),
            (i, i.weight(), m, v),
            "{i:?}"
        );
    }
}

#[test]
fn weights_are_fixed_and_sum_to_100() {
    assert_eq!(INPUTS.iter().map(|i| i.weight()).sum::<u32>(), 100);
}

#[test]
fn all_zero_scores_zero_and_all_full_scores_100() {
    let z = score(&all(Some(0)));
    assert_eq!((z.score, z.not_measured.len()), (0, 0));
    let f = score(&all(Some(100)));
    assert_eq!((f.score, f.not_measured.len()), (100, 0));
}

#[test]
fn each_input_moves_only_its_own_weighted_share() {
    for input in INPUTS {
        // Full credit everywhere but this input: the score drops by its weight.
        let g = score(&with(all(Some(100)), input, Some(0)));
        assert_eq!(g.score, 100 - input.weight(), "{input:?}");
        check_rows(&g, input, true, 0, 100);
    }
}

#[test]
fn unmeasured_input_contributes_zero_and_is_listed() {
    for input in INPUTS {
        let g = score(&with(all(Some(100)), input, None));
        assert_eq!(g.score, 100 - input.weight(), "{input:?}");
        assert_eq!(g.not_measured, [input], "{input:?}");
        check_rows(&g, input, false, 0, 100);
    }
}

#[test]
fn credit_above_100_is_unmeasured_and_exactly_100_is_measured() {
    for bad in [101, 150, u32::MAX] {
        let g = score(&with(all(Some(100)), Input::MutationKill, Some(bad)));
        assert_eq!(g.score, 55, "{bad}");
        assert_eq!(g.not_measured, [Input::MutationKill], "{bad}");
        check_rows(&g, Input::MutationKill, false, 0, 100);
    }
    let g = score(&with(all(Some(0)), Input::MutationKill, Some(100)));
    assert_eq!((g.score, g.not_measured.len()), (45, 0));
}

#[test]
fn json_is_the_documented_shape_with_one_unmeasured_input() {
    // Every input but falsifier_strength is measured at 100: score 45+15+10+10.
    let g = score(&with(all(Some(100)), Input::FalsifierStrength, None));
    assert_eq!(
        serde_json::to_value(&g).unwrap(),
        serde_json::json!({
            "score": 80,
            "inputs": [
                {"input": "mutation_kill", "weight": 45, "measured": true, "value": 100},
                {"input": "falsifier_strength", "weight": 20, "measured": false, "value": 0},
                {"input": "flake_credit", "weight": 15, "measured": true, "value": 100},
                {"input": "unmeasured_credit", "weight": 10, "measured": true, "value": 100},
                {"input": "run_time_credit", "weight": 10, "measured": true, "value": 100}
            ],
            "not_measured": ["falsifier_strength"]
        })
    );
}

#[test]
fn json_marks_every_input_measured_when_none_is_missing() {
    let g = score(&all(Some(50)));
    let v = serde_json::to_value(&g).unwrap();
    assert_eq!(v["score"], 50);
    assert_eq!(v["not_measured"], serde_json::json!([]));
    let rows = v["inputs"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    assert!(rows
        .iter()
        .all(|r| r["measured"] == true && r["value"] == 50));
}

fn live(score: u32) -> RecordedGate {
    RecordedGate {
        score: Some(score),
        retired: false,
    }
}

#[test]
fn deleting_a_gate_does_not_raise_the_total() {
    let before = repo_total(&[live(80), live(60)]);
    assert_eq!(before, 70);
    // The second gate is deleted but not retired: it stays in the denominator at 0.
    let gone = RecordedGate {
        score: None,
        retired: false,
    };
    let after = repo_total(&[live(80), gone]);
    assert_eq!(after, 40);
    assert!(after <= before);
}

#[test]
fn only_retirement_on_record_removes_a_gate_from_the_total() {
    let retired = RecordedGate {
        score: None,
        retired: true,
    };
    assert_eq!(repo_total(&[live(80), retired]), 80);
}

#[test]
fn total_is_the_floored_mean_of_live_gates() {
    assert_eq!(repo_total(&[live(90), live(75), live(50)]), 71);
}

#[test]
fn empty_or_all_retired_record_totals_zero() {
    assert_eq!(repo_total(&[]), 0);
    let retired = RecordedGate {
        score: Some(100),
        retired: true,
    };
    assert_eq!(repo_total(&[retired]), 0);
}

#[test]
fn score_above_100_is_clamped_to_100() {
    assert_eq!(repo_total(&[live(200)]), 100);
}

#[test]
fn two_maximal_scores_do_not_overflow() {
    assert_eq!(repo_total(&[live(u32::MAX), live(u32::MAX)]), 100);
}

#[test]
fn out_of_range_score_mixed_with_absent_gate_is_clamped() {
    // Clamped: 100, 0 (absent), 50 -> floored mean 50.
    let absent = RecordedGate {
        score: None,
        retired: false,
    };
    assert_eq!(repo_total(&[live(200), absent, live(50)]), 50);
}

#[test]
fn rate_credit_is_the_floored_percentage_of_good_runs() {
    assert_eq!(rate_credit(0, 50), Some(100));
    assert_eq!(rate_credit(50, 50), Some(0));
    assert_eq!(rate_credit(1, 50), Some(98));
    assert_eq!(rate_credit(25, 50), Some(50));
    assert_eq!(rate_credit(1, 3), Some(66));
    assert_eq!(rate_credit(u32::MAX, u32::MAX), Some(0));
    assert_eq!(rate_credit(0, u32::MAX), Some(100));
}

#[test]
fn rate_credit_is_none_for_zero_runs_or_bad_above_runs() {
    assert_eq!(rate_credit(0, 0), None);
    assert_eq!(rate_credit(51, 50), None);
}

#[test]
fn rate_credit_feeds_flake_credit_into_score() {
    // Flake credit 50; every other input at 100:
    // 45*100 + 20*100 + 15*50 + 10*100 + 10*100 = 9250, floored /100 = 92.
    let flake = rate_credit(25, 50);
    assert_eq!(flake, Some(50));
    let g = score(&with(all(Some(100)), Input::FlakeCredit, flake));
    assert_eq!(g.score, 92);
    assert!(g.not_measured.is_empty());
}

#[test]
fn mutation_kill_credit_is_the_floored_share_of_generated_mutants() {
    assert_eq!(mutation_kill_credit(&[true, false, true], 3), Some(66));
    assert_eq!(mutation_kill_credit(&[true, false], 2), Some(50));
    // All killed and none killed are the boundaries.
    assert_eq!(mutation_kill_credit(&[true; 4], 4), Some(100));
    assert_eq!(mutation_kill_credit(&[false; 4], 4), Some(0));
}

#[test]
fn mutation_kill_credit_is_none_for_empty_or_impossible_reports() {
    assert_eq!(mutation_kill_credit(&[], 5), None);
    assert_eq!(mutation_kill_credit(&[true], 0), None);
    assert_eq!(mutation_kill_credit(&[true, true, true], 2), None);
}

#[test]
fn mutation_kill_credit_moves_only_its_weighted_share() {
    // 1 of 2 killed: credit 50, so 45 * 50 = 2250 of 4500; score 77.
    let g = score(&with(
        all(Some(100)),
        Input::MutationKill,
        mutation_kill_credit(&[true, false], 2),
    ));
    assert_eq!(g.score, 77);
    check_rows(&g, Input::MutationKill, true, 50, 100);
}

#[test]
fn empty_mutation_report_is_not_measured_and_never_full_credit() {
    let g = score(&with(
        all(Some(100)),
        Input::MutationKill,
        mutation_kill_credit(&[], 5),
    ));
    assert_eq!(g.score, 55);
    assert_eq!(g.not_measured, [Input::MutationKill]);
    check_rows(&g, Input::MutationKill, false, 0, 100);
}

#[test]
fn deleting_a_mutant_from_the_report_cannot_raise_the_credit() {
    // 2 of 4 generated killed. A missing row still counts in the denominator.
    let report = [true, false, true, false];
    let before = mutation_kill_credit(&report, 4).unwrap();
    assert_eq!(before, 50);
    for i in 0..report.len() {
        let mut less = report.to_vec();
        less.remove(i);
        let after = mutation_kill_credit(&less, 4).unwrap();
        assert!(after <= before, "removing row {i} gave {after} > {before}");
    }
}

#[test]
fn run_time_credit_is_full_at_or_under_budget_and_less_over() {
    assert_eq!(run_time_credit(100, Some(100)), Some(100));
    assert_eq!(run_time_credit(50, Some(100)), Some(100));
    assert_eq!(run_time_credit(0, Some(100)), Some(100));
    assert_eq!(run_time_credit(101, Some(100)), Some(99));
    assert_eq!(run_time_credit(200, Some(100)), Some(50));
    assert_eq!(run_time_credit(u64::MAX, Some(u64::MAX)), Some(100));
}

#[test]
fn run_time_credit_is_none_for_missing_or_zero_budget() {
    assert_eq!(run_time_credit(10, None), None);
    assert_eq!(run_time_credit(10, Some(0)), None);
    assert_eq!(run_time_credit(0, Some(0)), None);
}

#[test]
fn run_time_credit_moves_only_its_weighted_share() {
    // Twice the budget: credit 50, so 10 * 50 = 500 of 1000; score 95.
    let g = score(&with(
        all(Some(100)),
        Input::RunTimeCredit,
        run_time_credit(200, Some(100)),
    ));
    assert_eq!(g.score, 95);
    check_rows(&g, Input::RunTimeCredit, true, 50, 100);
}

#[test]
fn missing_run_time_budget_is_not_measured() {
    let g = score(&with(
        all(Some(100)),
        Input::RunTimeCredit,
        run_time_credit(10, None),
    ));
    assert_eq!(g.score, 90);
    assert_eq!(g.not_measured, [Input::RunTimeCredit]);
    check_rows(&g, Input::RunTimeCredit, false, 0, 100);
}

#[test]
fn falsifier_credit_is_full_when_every_declared_falsifier_is_killed() {
    let contract = ["a", "b", "c", "d"];
    let bundle = [("a", true), ("b", true), ("c", true), ("d", true)];
    assert_eq!(falsifier_strength_credit(&contract, &bundle), Some(100));
}

#[test]
fn removed_falsifier_stays_in_the_denominator_so_credit_is_three_of_four() {
    // Four declared, one removed from the bundle, three killed: 3/4, not 3/3.
    let contract = ["a", "b", "c", "d"];
    let bundle = [("a", true), ("b", true), ("c", true)];
    assert_eq!(falsifier_strength_credit(&contract, &bundle), Some(75));
}

#[test]
fn falsifier_credit_moves_only_its_weighted_share() {
    // 3 of 4 killed: 20 * 75 = 1500 instead of 2000; score 95.
    let contract = ["a", "b", "c", "d"];
    let bundle = [("a", true), ("b", true), ("c", true)];
    let credit = falsifier_strength_credit(&contract, &bundle);
    let g = score(&with(all(Some(100)), Input::FalsifierStrength, credit));
    assert_eq!(g.score, 95);
    check_rows(&g, Input::FalsifierStrength, true, 75, 100);
}

#[test]
fn all_falsifiers_removed_scores_zero_and_is_not_measured() {
    let contract = ["a", "b", "c", "d"];
    let credit = falsifier_strength_credit(&contract, &[]);
    let g = score(&with(all(Some(100)), Input::FalsifierStrength, credit));
    assert_eq!(g.score, 80);
    assert_eq!(g.not_measured, [Input::FalsifierStrength]);
    check_rows(&g, Input::FalsifierStrength, false, 0, 100);
}

#[test]
fn empty_contract_has_no_falsifier_credit_and_no_division() {
    let credit = falsifier_strength_credit(&[], &[("a", true)]);
    let g = score(&with(all(Some(100)), Input::FalsifierStrength, credit));
    assert_eq!(g.score, 80);
    assert_eq!(g.not_measured, [Input::FalsifierStrength]);
    check_rows(&g, Input::FalsifierStrength, false, 0, 100);
}

#[test]
fn bundle_falsifier_absent_from_contract_does_not_raise_credit() {
    // "z" killed the gate but is not declared: it cannot count.
    let contract = ["a", "b"];
    let bundle = [("a", true), ("z", true)];
    assert_eq!(falsifier_strength_credit(&contract, &bundle), Some(50));
    // Only an undeclared falsifier is present: nothing from the contract is measured.
    assert_eq!(falsifier_strength_credit(&["a"], &[("z", true)]), None);
}

#[test]
fn present_but_unkilled_falsifier_is_measured_at_zero() {
    assert_eq!(falsifier_strength_credit(&["a"], &[("a", false)]), Some(0));
}
