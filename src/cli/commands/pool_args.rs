//! CLI arguments for `forjar pool` (#1905).

use crate::core::pool_plan::Caps;
use crate::core::pool_reconcile::HARD_TTL_SECS;
use clap::{Args, Subcommand};

/// Cloud host pool subcommands.
#[derive(Subcommand, Debug)]
pub enum PoolCmd {
    /// Plan pool actions from a snapshot JSON on stdin; one JSON action per line on stdout
    Plan(PoolPlanArgs),
    /// Decide one scale action from a pool snapshot JSON on stdin; one JSON action on stdout
    Reconcile(PoolReconcileArgs),
}

/// Flags for `forjar pool reconcile`.
#[derive(Args, Debug)]
pub struct PoolReconcileArgs {
    /// Host cap: no scale-up at or above this many hosts
    #[arg(long)]
    pub max_hosts: u32,
}

/// Flags for `forjar pool plan`.
#[derive(Args, Debug)]
pub struct PoolPlanArgs {
    /// Maximum seats in the whole pool
    #[arg(long)]
    pub max_seats: u32,
    /// Maximum seats sharing one label set
    #[arg(long)]
    pub max_seats_per_labels: u32,
    /// Maximum seats launched in one tick
    #[arg(long)]
    pub max_launch_per_tick: u32,
    /// Seat age in seconds before it is retired (defaults to the hard TTL)
    #[arg(long, default_value_t = HARD_TTL_SECS)]
    pub max_age_secs: u64,
    /// Idle seconds before a seat is retired
    #[arg(long, default_value_t = 600)]
    pub idle_retire_secs: u64,
}

impl PoolPlanArgs {
    /// Map the flags onto the planner's caps, field for field.
    pub fn caps(&self) -> Caps {
        Caps {
            max_seats: self.max_seats,
            max_seats_per_labels: self.max_seats_per_labels,
            max_launch_per_tick: self.max_launch_per_tick,
            max_age_secs: self.max_age_secs,
            idle_retire_secs: self.idle_retire_secs,
        }
    }
}
