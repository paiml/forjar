//! Thin CLI handler for `forjar pool plan` (#894).
//!
//! All decisions live in `crate::core::pool_plan`. This module reads a
//! `Snapshot` JSON document and prints the planned actions as JSON; it never
//! launches, retires or drains anything.

use super::commands::PoolCmd;
use crate::core::error::ForjarError;
use crate::core::pool_plan::{plan, Caps, Snapshot};
use std::io::{self, Read, Write};

/// Dispatch `forjar pool <subcommand>`.
pub(crate) fn dispatch_pool(cmd: PoolCmd) -> Result<(), ForjarError> {
    dispatch_pool_with(cmd, &mut io::stdin().lock(), &mut io::stdout().lock())
}

/// `dispatch_pool` with injectable reader/writer: maps the flags to `Caps`, then plans.
pub(crate) fn dispatch_pool_with(
    cmd: PoolCmd,
    reader: &mut dyn Read,
    writer: &mut dyn Write,
) -> Result<(), ForjarError> {
    match cmd {
        PoolCmd::Plan {
            max_seats,
            max_seats_per_labels,
            max_launch_per_tick,
            max_age_secs,
            idle_retire_secs,
        } => {
            let caps = Caps {
                max_seats,
                max_seats_per_labels,
                max_launch_per_tick,
                max_age_secs,
                idle_retire_secs,
            };
            run_plan(&caps, reader, writer)
        }
    }
}

/// Execute `pool plan` with injectable reader/writer for testing.
pub(crate) fn run_plan(
    caps: &Caps,
    reader: &mut dyn Read,
    writer: &mut dyn Write,
) -> Result<(), ForjarError> {
    let mut raw = String::new();
    reader
        .read_to_string(&mut raw)
        .map_err(|e| ForjarError::other(format!("failed to read Snapshot from stdin: {e}")))?;
    let snapshot: Snapshot = serde_json::from_str(&raw)
        .map_err(|e| ForjarError::validation(format!("failed to parse Snapshot JSON: {e}")))?;
    let actions = plan(&snapshot, caps).map_err(|e| ForjarError::validation(e.to_string()))?;
    let json = serde_json::to_string_pretty(&actions)
        .map_err(|e| ForjarError::other(format!("failed to serialize pool plan: {e}")))?;
    writeln!(writer, "{json}")
        .map_err(|e| ForjarError::other(format!("failed to write pool plan: {e}")))
}
