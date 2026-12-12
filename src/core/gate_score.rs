//! Pure per-gate score (forjar#1924 slice 1). Each input is a credit in
//! 0..=100, higher is better; the caller converts failure rates into credits.
//! An input that is `None` or above 100 contributes 0 and is listed in
//! `GateScore::not_measured`. It is never dropped.

/// One scored input, in report order. Serialises as its snake_case name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    MutationKill,
    FalsifierStrength,
    FlakeCredit,
    UnmeasuredCredit,
    RunTimeCredit,
}

/// Every input, in report order.
pub const INPUTS: [Input; 5] = [
    Input::MutationKill,
    Input::FalsifierStrength,
    Input::FlakeCredit,
    Input::UnmeasuredCredit,
    Input::RunTimeCredit,
];

impl Input {
    /// Weight in points; the five weights sum to 100.
    pub const fn weight(self) -> u32 {
        match self {
            Input::MutationKill => 45,
            Input::FalsifierStrength => 20,
            Input::FlakeCredit => 15,
            Input::UnmeasuredCredit => 10,
            Input::RunTimeCredit => 10,
        }
    }
}

/// The credit for each input. `None` means the input could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateInputs {
    pub mutation_kill: Option<u32>,
    pub falsifier_strength: Option<u32>,
    pub flake_credit: Option<u32>,
    pub unmeasured_credit: Option<u32>,
    pub run_time_credit: Option<u32>,
}

impl GateInputs {
    fn value(&self, input: Input) -> Option<u32> {
        match input {
            Input::MutationKill => self.mutation_kill,
            Input::FalsifierStrength => self.falsifier_strength,
            Input::FlakeCredit => self.flake_credit,
            Input::UnmeasuredCredit => self.unmeasured_credit,
            Input::RunTimeCredit => self.run_time_credit,
        }
    }
}

/// How one input entered the score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct InputScore {
    pub input: Input,
    pub weight: u32,
    pub measured: bool,
    /// The credit used in the score; 0 when unmeasured.
    pub value: u32,
}

/// Serialises as `{score, inputs: [{input, weight, measured, value}], not_measured}`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct GateScore {
    /// 0..=100.
    pub score: u32,
    /// One row per input, in `INPUTS` order.
    pub inputs: Vec<InputScore>,
    /// The unmeasured inputs, in `INPUTS` order.
    pub not_measured: Vec<Input>,
}

/// `sum(weight * credit) / 100`, with unmeasured inputs at 0.
pub fn score(inputs: &GateInputs) -> GateScore {
    let rows: Vec<InputScore> = INPUTS
        .iter()
        .map(|&input| {
            let credit = inputs.value(input).filter(|v| *v <= 100);
            let (measured, value) = (credit.is_some(), credit.unwrap_or(0));
            InputScore {
                input,
                weight: input.weight(),
                measured,
                value,
            }
        })
        .collect();
    let weighted: u32 = rows.iter().map(|r| r.weight * r.value).sum();
    let not_measured = rows
        .iter()
        .filter(|r| !r.measured)
        .map(|r| r.input)
        .collect();
    GateScore {
        score: weighted / 100,
        inputs: rows,
        not_measured,
    }
}

/// Credit for a count of bad runs out of runs; the caller passes the flake
/// count or the UNMEASURED count over the last 50 runs. `None` when `runs`
/// is 0 or `bad` exceeds `runs` (unmeasured input). Otherwise the floored
/// percentage of good runs, `(runs - bad) * 100 / runs`, in 0..=100.
pub fn rate_credit(bad: u32, runs: u32) -> Option<u32> {
    if runs == 0 || bad > runs {
        return None;
    }
    Some(((runs - bad) as u64 * 100 / runs as u64) as u32)
}

/// Mutation kill credit. `caught` holds one flag per mutant in the report
/// (true = killed); `generated` is the mutant count the tree produces. The
/// denominator is `generated`, so a mutant missing from the report counts as
/// not killed. `None` (unmeasured) for an empty report, `generated == 0`, or
/// more rows than generated mutants. An unreadable report is passed as `None`
/// to `GateInputs`. Otherwise the floored percentage killed.
pub fn mutation_kill_credit(caught: &[bool], generated: u32) -> Option<u32> {
    if caught.is_empty() || generated == 0 || caught.len() > generated as usize {
        return None;
    }
    let killed = caught.iter().filter(|k| **k).count() as u64;
    Some((killed * 100 / u64::from(generated)) as u32)
}

/// Falsifier strength credit. `contract` lists the falsifiers the gate declares
/// (N); `bundle` holds `(name, killed)` for each falsifier in the proof bundle.
/// The denominator is always N: a contract falsifier missing from the bundle
/// counts as not killed, and a bundle entry absent from the contract is ignored.
/// `None` (unmeasured) when the contract is empty or no contract falsifier
/// appears in the bundle. Otherwise the floored percentage of contract
/// falsifiers killed. A present but unkilled falsifier gives `Some(0)`, measured.
pub fn falsifier_strength_credit(contract: &[&str], bundle: &[(&str, bool)]) -> Option<u32> {
    let present = contract
        .iter()
        .filter(|id| bundle.iter().any(|(b, _)| b == *id))
        .count();
    if present == 0 {
        return None;
    }
    let killed = contract
        .iter()
        .filter(|id| bundle.iter().any(|(b, k)| b == *id && *k))
        .count();
    Some((killed as u64 * 100 / contract.len() as u64) as u32)
}

/// Run time credit, both in milliseconds. `None` (unmeasured) when the budget
/// is missing or zero. At or under budget earns 100; over budget earns the
/// floored `budget * 100 / elapsed`, so twice the budget earns 50.
pub fn run_time_credit(elapsed_ms: u64, budget_ms: Option<u64>) -> Option<u32> {
    let budget = budget_ms.filter(|b| *b > 0)?;
    let ratio = u128::from(budget) * 100 / u128::from(elapsed_ms.max(1));
    Some(ratio.min(100) as u32)
}

/// One gate in the record. `score` is `None` when the gate is no longer in the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedGate {
    pub score: Option<u32>,
    pub retired: bool,
}

/// Floored mean of the non-retired gates, a gate absent from the tree
/// counting 0. Retirement on record is the only way a gate leaves the
/// denominator, so deleting a gate can never raise the total. No gates: 0.
/// Each score is clamped to 0..=100 first, so the total stays in 0..=100
/// and the sum cannot overflow.
pub fn repo_total(records: &[RecordedGate]) -> u32 {
    let (sum, count) = records
        .iter()
        .filter(|r| !r.retired)
        .fold((0u64, 0u64), |(s, n), r| {
            (s + u64::from(r.score.unwrap_or(0).min(100)), n + 1)
        });
    if count == 0 {
        0
    } else {
        // A mean of values in 0..=100 is itself in 0..=100, so this fits u32.
        (sum / count) as u32
    }
}
