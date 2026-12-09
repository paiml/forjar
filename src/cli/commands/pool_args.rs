//! CLI arguments for `forjar pool`.

use crate::core::pool_reconcile::HARD_TTL_SECS;
use clap::Subcommand;

/// Cloud host pool subcommands (#894).
#[derive(Subcommand, Debug)]
pub enum PoolCmd {
    /// Dry-run: read a pool Snapshot (JSON, stdin) and print the actions the pool would take
    Plan {
        /// Maximum seats alive across all label sets
        #[arg(long)]
        max_seats: u32,
        /// Maximum seats alive for one label set
        #[arg(long)]
        max_seats_per_labels: u32,
        /// Maximum seats launched in one tick
        #[arg(long)]
        max_launch_per_tick: u32,
        /// Seat max age in seconds; values above the 12 h hard TTL are clamped to it
        #[arg(long, default_value_t = HARD_TTL_SECS)]
        max_age_secs: u64,
        /// Retire an idle seat after this many seconds with an empty queue
        #[arg(long, default_value_t = 600)]
        idle_retire_secs: u64,
    },
}
