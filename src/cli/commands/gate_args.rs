//! CLI arguments for `forjar gate` (#2033).

use clap::{Args, Subcommand};
use std::path::PathBuf;

/// Gate proof subcommands.
#[derive(Subcommand, Debug)]
pub enum GateCmd {
    /// Verify a proof bundle against its signing token (never exits 0 yet)
    VerifyProof(VerifyProofArgs),
}

/// Flags for `forjar gate verify-proof`.
#[derive(Args, Debug)]
pub struct VerifyProofArgs {
    /// Proof bundle (JSON)
    pub bundle: PathBuf,
    /// Signing token (JSON claims); a missing file counts as unsigned
    #[arg(long)]
    pub token: Option<PathBuf>,
}
