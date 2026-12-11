//! Tests for the pure gate scorer (forjar#1924 slice 1).

use super::gate_score::{score, GateInputs, GateScore, Input, INPUTS};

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
