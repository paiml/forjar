//! Pure per-gate score (forjar#1924, slice 1): a 0 to 100 value over five
//! weighted inputs. Every input is a credit in 0..=100 where higher is better;
//! the caller converts failure-style rates (flake, UNMEASURED) into credits
//! (`100 - rate`) before scoring.
//!
//! An input that is `None`, or above 100, is unmeasured: it contributes 0 and
//! is named in `GateScore::not_measured`. It is never dropped from the score.
//! No I/O here; the `forjar gate score` CLI is a later slice.

/// One scored input. Declaration order is the fixed report order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// Weight in points. The five weights sum to 100.
    pub const fn weight(self) -> u32 {
        match self {
            Input::MutationKill => 45,
            Input::FalsifierStrength => 20,
            Input::FlakeCredit => 15,
            Input::UnmeasuredCredit => 10,
            Input::RunTimeCredit => 10,
        }
    }

    /// Stable name used in the not-measured list.
    pub const fn name(self) -> &'static str {
        match self {
            Input::MutationKill => "mutation_kill",
            Input::FalsifierStrength => "falsifier_strength",
            Input::FlakeCredit => "flake_credit",
            Input::UnmeasuredCredit => "unmeasured_credit",
            Input::RunTimeCredit => "run_time_credit",
        }
    }
}

/// The credit for each input. `None` means the input could not be read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputScore {
    pub input: Input,
    pub weight: u32,
    pub measured: bool,
    /// The credit used in the score; 0 when unmeasured.
    pub value: u32,
}

/// The score for one gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateScore {
    /// 0..=100.
    pub score: u32,
    /// One row per input, in `INPUTS` order.
    pub inputs: Vec<InputScore>,
    /// Names of the unmeasured inputs, in `INPUTS` order.
    pub not_measured: Vec<&'static str>,
}

/// Score one gate: `sum(weight * credit) / 100`, with unmeasured inputs at 0.
pub fn score(inputs: &GateInputs) -> GateScore {
    let mut weighted = 0;
    let mut rows = Vec::with_capacity(INPUTS.len());
    let mut not_measured = Vec::new();
    for input in INPUTS {
        let weight = input.weight();
        let credit = inputs.value(input).filter(|v| *v <= 100);
        let measured = credit.is_some();
        let value = credit.unwrap_or(0);
        if !measured {
            not_measured.push(input.name());
        }
        weighted += weight * value;
        rows.push(InputScore {
            input,
            weight,
            measured,
            value,
        });
    }
    GateScore {
        score: weighted / 100,
        inputs: rows,
        not_measured,
    }
}
