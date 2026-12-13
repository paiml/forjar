//! CLI arguments for `forjar gate` (#2033).

use clap::{Args, Subcommand};
use std::path::PathBuf;

/// Gate proof subcommands.
#[derive(Subcommand, Debug)]
pub enum GateCmd {
    /// Verify a proof bundle against its signing token (never exits 0 yet)
    VerifyProof(VerifyProofArgs),
    /// Report each gate's comply rules (C1, C2); exit 0 pass, 1 fail, 2 nothing evaluated or unmeasured
    ///
    /// C2 (the committed gate script equals a fresh generation) is reported NOT
    /// MEASURED until a generator is named (forjar#2103). A run with an unmeasured
    /// row and no failure exits 2; a failed row exits 1 and outranks it.
    Comply(ComplyArgs),
    /// Score one gate 0 to 100 as JSON; exits 0 for any score (a score never blocks)
    ///
    /// Only the gate's own inputs are scored, and none is measured yet, so the
    /// score is 0 with every input listed under `not_measured`.
    Score(GateScoreArgs),
}

/// Flags for `forjar gate score`.
#[derive(Args, Debug)]
pub struct GateScoreArgs {
    /// The gate to score
    pub gate: Option<String>,
    /// Path to forjar.yaml
    #[arg(short, long, default_value = "forjar.yaml")]
    pub file: PathBuf,
}

/// Flags for `forjar gate comply`.
#[derive(Args, Debug)]
pub struct ComplyArgs {
    /// The gate to report on
    #[arg(conflicts_with = "all")]
    pub gate: Option<String>,
    /// Report every gate in the config
    #[arg(long, conflicts_with = "gate")]
    pub all: bool,
    /// Path to forjar.yaml
    #[arg(short, long, default_value = "forjar.yaml")]
    pub file: PathBuf,
    /// Output as JSON
    #[arg(long)]
    pub json: bool,
}

/// Flags for `forjar gate verify-proof`.
#[derive(Args, Debug)]
pub struct VerifyProofArgs {
    /// Proof bundle (JSON)
    pub bundle: PathBuf,
    /// Signing token (JSON claims); a missing file counts as unsigned
    #[arg(long)]
    pub token: Option<PathBuf>,
    /// Expected repository (`owner/name`); a token claim must equal it
    #[arg(long, default_value = "")]
    pub repository: String,
    /// Expected signing workflow path; a token claim must equal it
    #[arg(long, default_value = "")]
    pub workflow: String,
    /// Expected default-branch ref (`refs/heads/...`); a token claim must equal it
    #[arg(long = "ref", default_value = "")]
    pub git_ref: String,
}
