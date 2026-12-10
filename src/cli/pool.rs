//! Pool plan handler (#1904): snapshot JSON in from any reader, plan JSON out
//! to any writer. Nothing here spawns a process or touches the clock.

use super::commands::PoolCmd;
use crate::core::error::ForjarError;
use crate::core::pool_plan::{plan, Action, Caps, Snapshot};
use std::io::{Read, Write};

/// Dispatch `forjar pool <subcommand>` over stdin and stdout.
pub(crate) fn dispatch_pool(cmd: PoolCmd) -> Result<(), ForjarError> {
    match cmd {
        PoolCmd::Plan(args) => run_plan(
            &args.caps(),
            std::io::stdin().lock(),
            std::io::stdout().lock(),
        ),
    }
}

/// Read a snapshot, plan it, write one JSON object per action (one per line).
/// `Nothing` actions print nothing. Bad input is `Validation`; I/O failures are
/// `Other` and named. All output is written only after the plan succeeded.
pub fn run_plan<R: Read, W: Write>(
    caps: &Caps,
    mut reader: R,
    mut writer: W,
) -> Result<(), ForjarError> {
    let mut raw = String::new();
    reader
        .read_to_string(&mut raw)
        .map_err(|e| ForjarError::other(format!("pool plan: cannot read snapshot: {e}")))?;
    let snap: Snapshot = serde_json::from_str(&raw)
        .map_err(|e| ForjarError::validation(format!("pool plan: bad snapshot: {e}")))?;
    let actions =
        plan(&snap, caps).map_err(|e| ForjarError::validation(format!("pool plan: {e}")))?;
    let mut out = String::new();
    for a in actions
        .iter()
        .filter(|a| !matches!(a, Action::Nothing { .. }))
    {
        let line = serde_json::to_string(a)
            .map_err(|e| ForjarError::other(format!("pool plan: cannot encode action: {e}")))?;
        out.push_str(&line);
        out.push('\n');
    }
    writer
        .write_all(out.as_bytes())
        .and_then(|()| writer.flush())
        .map_err(|e| ForjarError::other(format!("pool plan: cannot write plan: {e}")))
}
