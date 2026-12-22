//! `forjar observe`: read this machine once and print one JSON line per value.

use super::commands::ObserveArgs;
use crate::core::error::ForjarError;
use crate::core::host_observe::{self, Sample, Status};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn cmd_observe(args: &ObserveArgs) -> Result<(), ForjarError> {
    let host = match &args.host {
        Some(h) => h.trim().to_string(),
        None => std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default(),
    };
    let host = host.trim();
    if host.is_empty() {
        return Err(ForjarError::other(
            "no host name: /proc/sys/kernel/hostname is empty or unreadable; pass --host NAME",
        ));
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ForjarError::other("the clock is before 1970; refusing to record it"))?
        .as_secs();
    let rows = host_observe::collect(Path::new("/proc"), cfg!(target_os = "linux"));
    let mut out = std::io::stdout().lock();
    for r in &rows {
        if r.status == Status::NotMeasured {
            eprintln!("observe: {} not measured: {}", r.signal, r.reason);
        }
        writeln!(out, "{}", json_line(r, host, ts))
            .map_err(|e| ForjarError::other(format!("write stdout: {e}")))?;
    }
    Ok(())
}

fn json_line(r: &Sample, host: &str, ts: u64) -> String {
    serde_json::json!({
        "host": host, "signal": r.signal, "entity": "", "value_num": r.value_num,
        "value_text": r.value_text, "unit": r.unit, "ts": ts, "src": host,
        "status": r.status,
    })
    .to_string()
}
