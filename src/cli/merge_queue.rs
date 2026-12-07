//! Thin CLI handlers for `forjar merge-queue`.
//!
//! All merge-queue decision logic lives in `crate::core::merge_queue`.
//! This module handles YAML/JSON/JSONL I/O only and never mutates GitHub:
//! `--apply` emits a live-mode plan (`shadow = false`) on stdout for an
//! external adapter to actuate.

use super::commands::MergeQueueCmd;
use crate::core::error::ForjarError;
use crate::core::merge_queue::{
    reconcile, verify_shadow_window, QueueInput, QueuePolicy, ReconcilePlan, ShadowCheckResult,
    ShadowLedgerEntry,
};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Dispatch `forjar merge-queue <subcommand>`.
pub(crate) fn dispatch_merge_queue(cmd: MergeQueueCmd) -> Result<(), ForjarError> {
    match cmd {
        MergeQueueCmd::Reconcile {
            policy,
            ledger,
            shadow: _,
            apply,
        } => {
            let mut stdin = io::stdin().lock();
            let mut stdout = io::stdout().lock();
            // `--apply` emits a live-mode plan (`shadow = false`) without mutating
            // GitHub directly; an external adapter performs actuation.
            run_reconcile(&policy, ledger.as_deref(), !apply, &mut stdin, &mut stdout)
        }
        MergeQueueCmd::ShadowCheck { ledger, min_secs } => {
            let mut stdout = io::stdout().lock();
            run_shadow_check(&ledger, min_secs, &mut stdout)
        }
    }
}

/// Load a [`QueuePolicy`] YAML file from disk.
pub(crate) fn load_policy(path: &Path) -> Result<QueuePolicy, ForjarError> {
    let raw = fs::read_to_string(path).map_err(|e| {
        ForjarError::other(format!("failed to read policy {}: {e}", path.display()))
    })?;
    serde_yaml_ng::from_str(&raw).map_err(|e| {
        ForjarError::validation(format!(
            "failed to parse policy YAML {}: {e}",
            path.display()
        ))
    })
}

/// Append one compact [`ShadowLedgerEntry`] JSONL line to `path`.
pub(crate) fn append_ledger_entry(
    path: &Path,
    entry: &ShadowLedgerEntry,
) -> Result<(), ForjarError> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| {
            ForjarError::other(format!(
                "failed to create ledger dir {}: {e}",
                parent.display()
            ))
        })?;
    }
    let line = serde_json::to_string(entry)
        .map_err(|e| ForjarError::other(format!("failed to serialize ledger entry: {e}")))?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| {
            ForjarError::other(format!("failed to open ledger {}: {e}", path.display()))
        })?;
    writeln!(file, "{line}")
        .map_err(|e| ForjarError::other(format!("failed to append ledger {}: {e}", path.display())))
}

/// Read all [`ShadowLedgerEntry`] records from a JSONL ledger file.
pub(crate) fn read_ledger_entries(path: &Path) -> Result<Vec<ShadowLedgerEntry>, ForjarError> {
    let raw = fs::read_to_string(path).map_err(|e| {
        ForjarError::other(format!("failed to read ledger {}: {e}", path.display()))
    })?;
    let mut entries = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let entry: ShadowLedgerEntry = serde_json::from_str(trimmed).map_err(|e| {
            ForjarError::validation(format!(
                "invalid JSONL at {} line {}: {e}",
                path.display(),
                idx + 1
            ))
        })?;
        entries.push(entry);
    }
    Ok(entries)
}

fn write_plan_json(plan: &ReconcilePlan, out: &mut dyn Write) -> Result<(), ForjarError> {
    let json = serde_json::to_string_pretty(plan)
        .map_err(|e| ForjarError::other(format!("failed to serialize reconcile plan: {e}")))?;
    writeln!(out, "{json}")
        .map_err(|e| ForjarError::other(format!("failed to write reconcile plan: {e}")))
}

fn write_shadow_check_json(
    result: &ShadowCheckResult,
    out: &mut dyn Write,
) -> Result<(), ForjarError> {
    let json = serde_json::to_string_pretty(result)
        .map_err(|e| ForjarError::other(format!("failed to serialize shadow-check result: {e}")))?;
    writeln!(out, "{json}")
        .map_err(|e| ForjarError::other(format!("failed to write shadow-check result: {e}")))
}

fn host_wall_clock_epoch() -> Result<u64, ForjarError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|e| ForjarError::other(format!("host wall clock precedes UNIX_EPOCH: {e}")))
}

/// Execute `merge-queue reconcile` with injectable reader/writer for testing.
///
/// Ledger entries are always stamped from the host wall clock (`SystemTime::now`),
/// never from caller-supplied `input.state.now_epoch`, so shadow soak windows
/// cannot be forged via stdin timestamps.
pub(crate) fn run_reconcile(
    policy_path: &Path,
    ledger_path: Option<&Path>,
    shadow: bool,
    reader: &mut dyn Read,
    writer: &mut dyn Write,
) -> Result<(), ForjarError> {
    let mut policy = load_policy(policy_path)?;
    policy.shadow = shadow;

    let mut raw_input = String::new();
    reader
        .read_to_string(&mut raw_input)
        .map_err(|e| ForjarError::other(format!("failed to read QueueInput from stdin: {e}")))?;
    let input: QueueInput = serde_json::from_str(&raw_input)
        .map_err(|e| ForjarError::validation(format!("failed to parse QueueInput JSON: {e}")))?;

    let plan = reconcile(&policy, &input.state, &input.prs);
    write_plan_json(&plan, writer)?;

    if let Some(path) = ledger_path {
        let wall_ts = host_wall_clock_epoch()?;
        append_ledger_entry(path, &plan.to_ledger_entry(wall_ts))?;
    }

    if !plan.faults.is_empty() {
        return Err(ForjarError::other(format!(
            "reconcile faults: {}",
            plan.faults.join("; ")
        )));
    }
    if plan.serial_violation {
        return Err(ForjarError::other(
            "reconcile detected a serial cap violation",
        ));
    }
    Ok(())
}

/// Execute `merge-queue shadow-check` with injectable writer for testing.
pub(crate) fn run_shadow_check(
    ledger_path: &Path,
    min_secs: u64,
    writer: &mut dyn Write,
) -> Result<(), ForjarError> {
    let entries = read_ledger_entries(ledger_path)?;
    let result = verify_shadow_window(&entries, min_secs);
    write_shadow_check_json(&result, writer)?;
    if !result.passed {
        return Err(ForjarError::other(format!(
            "shadow-check failed: {}",
            result.reasons.join("; ")
        )));
    }
    Ok(())
}
