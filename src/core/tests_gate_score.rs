//! Tests for the pure gate scorer (forjar#1924 slice 1). Each input must move
//! only its own weighted share, and an unmeasured input must count as 0 and be
//! named, never dropped.

use super::gate_score::{score, GateInputs, GateScore, Input, InputScore, INPUTS};

fn all(credit: Option<u32>) -> GateInputs {
    GateInputs {
        mutation_kill: credit,
        falsifier_strength: credit,
        flake_credit: credit,
        unmeasured_credit: credit,
        run_time_credit: credit,
    }
}

fn with(mut g: GateInputs, input: Input, credit: Option<u32>) -> GateInputs {
    match input {
        Input::MutationKill => g.mutation_kill = credit,
        Input::FalsifierStrength => g.falsifier_strength = credit,
        Input::FlakeCredit => g.flake_credit = credit,
        Input::UnmeasuredCredit => g.unmeasured_credit = credit,
        Input::RunTimeCredit => g.run_time_credit = credit,
    }
    g
}

/// Check the row for `input` (measured, value), and that every other row is
/// measured at `other`. Rows come back in `INPUTS` order with the right weight.
fn check_row(g: &GateScore, input: Input, measured: bool, value: u32, other: u32) {
    assert_eq!(
        g.inputs.iter().map(|r| r.input).collect::<Vec<_>>(),
        INPUTS.to_vec()
    );
    for r in &g.inputs {
        let (m, v) = if r.input == input {
            (measured, value)
        } else {
            (true, other)
        };
        let expect = InputScore {
            input: r.input,
            weight: r.input.weight(),
            measured: m,
            value: v,
        };
        assert_eq!(*r, expect, "{:?}", r.input);
    }
}

#[test]
fn weights_are_fixed_and_sum_to_100() {
    assert_eq!(INPUTS.map(Input::weight), [45, 20, 15, 10, 10]);
    assert_eq!(INPUTS.iter().map(|i| i.weight()).sum::<u32>(), 100);
}

#[test]
fn all_zero_credits_score_zero() {
    let g = score(&all(Some(0)));
    assert_eq!(g.score, 0);
    assert!(g.not_measured.is_empty());
    check_row(&g, Input::MutationKill, true, 0, 0);
}

#[test]
fn all_full_credit_scores_100() {
    let g = score(&all(Some(100)));
    assert_eq!(g.score, 100);
    assert!(g.not_measured.is_empty());
    check_row(&g, Input::MutationKill, true, 100, 100);
}

#[test]
fn each_input_moves_only_its_own_weighted_share() {
    for input in INPUTS {
        // Full credit everywhere but this input: the score drops by its weight.
        let g = score(&with(all(Some(100)), input, Some(0)));
        assert_eq!(g.score, 100 - input.weight(), "{input:?}");
        check_row(&g, input, true, 0, 100);

        // Zero everywhere but this input: the score is exactly its weight.
        let g = score(&with(all(Some(0)), input, Some(100)));
        assert_eq!(g.score, input.weight(), "{input:?}");
        check_row(&g, input, true, 100, 0);
    }
}

#[test]
fn unmeasured_input_contributes_zero_and_is_named() {
    for input in INPUTS {
        let g = score(&with(all(Some(100)), input, None));
        assert_eq!(g.score, 100 - input.weight(), "{input:?}");
        assert_eq!(g.not_measured, [input.name()], "{input:?}");
        check_row(&g, input, false, 0, 100);
    }
}

#[test]
fn all_unmeasured_scores_zero_and_names_every_input() {
    let g = score(&all(None));
    assert_eq!(g.score, 0);
    assert_eq!(
        g.not_measured,
        [
            "mutation_kill",
            "falsifier_strength",
            "flake_credit",
            "unmeasured_credit",
            "run_time_credit",
        ]
    );
}

#[test]
fn credit_above_100_is_unmeasured_and_exactly_100_is_measured() {
    for bad in [101, 150, u32::MAX] {
        let g = score(&with(all(Some(100)), Input::MutationKill, Some(bad)));
        assert_eq!(g.score, 55, "{bad}");
        assert_eq!(g.not_measured, ["mutation_kill"], "{bad}");
        check_row(&g, Input::MutationKill, false, 0, 100);
    }
    let g = score(&with(all(Some(0)), Input::MutationKill, Some(100)));
    assert_eq!(g.score, 45);
    assert!(g.not_measured.is_empty());
    check_row(&g, Input::MutationKill, true, 100, 0);
}

#[test]
fn becoming_unmeasured_never_raises_the_score() {
    let baseline = GateInputs {
        mutation_kill: Some(80),
        falsifier_strength: Some(60),
        flake_credit: Some(70),
        unmeasured_credit: Some(50),
        run_time_credit: Some(90),
    };
    let before = score(&baseline).score;
    for input in INPUTS {
        let after = score(&with(baseline, input, None)).score;
        assert!(after < before, "{input:?}: {after} vs {before}");
    }
}

#[test]
fn score_is_a_weighted_sum_over_100_with_one_floor() {
    // 45*50 + 20*50 + 15*50 + 10*50 + 10*50 = 5000, so exactly 50.
    let half = all(Some(50));
    assert_eq!(score(&half).score, 50);
    // 45*1 + 0 = 45 is below 100, so the single floor gives 0.
    let g = GateInputs {
        mutation_kill: Some(1),
        falsifier_strength: Some(0),
        flake_credit: Some(0),
        unmeasured_credit: Some(0),
        run_time_credit: Some(0),
    };
    assert_eq!(score(&g).score, 0);
}
