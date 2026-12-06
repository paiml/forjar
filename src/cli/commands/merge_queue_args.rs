//! CLI arguments for `forjar merge-queue`.

use clap::Subcommand;
use std::path::PathBuf;

/// Serial merge queue + auto-arm reconciler subcommands.
#[derive(Subcommand, Debug)]
pub enum MergeQueueCmd {
    /// Compute a deterministic merge-queue reconcile plan from stdin QueueInput JSON
    Reconcile {
        /// Path to the merge-queue policy YAML file
        #[arg(long)]
        policy: PathBuf,
        /// Optional path to append a ShadowLedgerEntry JSONL record
        #[arg(long)]
        ledger: Option<PathBuf>,
        /// Run in shadow mode (default; never authorizes live mutations)
        #[arg(long, conflicts_with = "apply")]
        shadow: bool,
        /// Emit a live-mode plan (shadow=false) without mutating GitHub directly; external adapter performs actuation
        #[arg(long, conflicts_with = "shadow")]
        apply: bool,
    },
    /// Verify a shadow-mode JSONL ledger meets soak duration with zero faults
    #[command(name = "shadow-check")]
    ShadowCheck {
        /// Path to the shadow ledger JSONL file
        #[arg(long)]
        ledger: PathBuf,
        /// Minimum required soak window span in seconds
        #[arg(long, default_value_t = 7200)]
        min_secs: u64,
    },
}
