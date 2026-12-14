//! Arguments for `forjar agent-hook`.

use clap::Args;
use std::path::PathBuf;

/// Judge one agent tool-call event read from stdin.
///
/// Exit codes: 0 conforms, 1 violation, 2 not measured, 3 nothing judged.
/// Only 0 is a pass.
#[derive(Args, Debug)]
pub struct AgentHookArgs {
    /// Hook event name, for example PreToolUse
    pub event: String,

    /// Directory of SHACL shape files (*.yaml)
    #[arg(long)]
    pub shapes: PathBuf,

    /// The pv binary that runs shape-validate
    #[arg(long, default_value = "pv")]
    pub pv: PathBuf,
}
