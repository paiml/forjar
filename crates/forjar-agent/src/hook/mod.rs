//! Agent tool-call hook: judges one Bash command against SHACL shapes.
//!
//! Exit codes (see [`judge`]):
//! - `0` every shape conforms;
//! - `1` at least one shape is violated;
//! - `2` not measured (bad input, unmodelled shell, missing shapes, pv failure);
//! - `3` nothing judged (no shapes, or no focus node).
//!
//! Only `0` is a pass. This module never blocks anything itself; the caller
//! decides what to do with the code.

pub mod event;
pub mod facts;
pub mod pv;
pub mod shell;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Verdict codes returned by the hook.
pub const CONFORMS: i32 = 0;
pub const VIOLATION: i32 = 1;
pub const NOT_MEASURED: i32 = 2;
pub const NOTHING_JUDGED: i32 = 3;

/// The hook's answer: an exit code and a one-line reason for stderr.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub code: i32,
    pub reason: String,
}

impl Verdict {
    fn new(code: i32, reason: impl Into<String>) -> Self {
        Self {
            code,
            reason: reason.into(),
        }
    }
}

/// Judges one event (its JSON text) against every `*.yaml` shape in `shapes_dir`.
pub fn judge(event_json: &str, shapes_dir: &Path, pv_bin: &Path) -> Verdict {
    let command = match event::bash_command(event_json) {
        Ok(Some(command)) => command,
        Ok(None) => return Verdict::new(NOTHING_JUDGED, "not a Bash command; nothing judged"),
        Err(e) => return Verdict::new(NOT_MEASURED, e),
    };
    let command_facts = match shell::facts(&command) {
        Ok(list) => list,
        Err(e) => return Verdict::new(NOT_MEASURED, format!("shell not measured: {e:?}")),
    };
    let shapes = match shape_files(shapes_dir) {
        Ok(list) if list.is_empty() => {
            return Verdict::new(NOTHING_JUDGED, "no shapes in directory; nothing judged")
        }
        Ok(list) => list,
        Err(e) => return Verdict::new(NOT_MEASURED, e),
    };
    let data = match write_facts(&command_facts) {
        Ok(path) => path,
        Err(e) => return Verdict::new(NOT_MEASURED, e),
    };
    let results: Vec<(String, i32)> = shapes
        .iter()
        .map(|shape| (shape_name(shape), shape_code(pv_bin, shape, &data)))
        .collect();
    let _ = fs::remove_file(&data);
    combine(&results)
}

/// Maps one `pv` run to a verdict code. Anything other than 0 to 3, and any
/// run that could not start, is not measured.
fn shape_code(pv_bin: &Path, shape: &Path, data: &Path) -> i32 {
    match pv::shape_validate(pv_bin, shape, data) {
        Ok(run) => match run.code {
            Some(code @ (CONFORMS | VIOLATION | NOT_MEASURED | NOTHING_JUDGED)) => code,
            _ => NOT_MEASURED,
        },
        Err(_) => NOT_MEASURED,
    }
}

/// Any violation wins, then not-measured, then nothing-judged; only if every
/// shape conforms is the result a pass.
fn combine(results: &[(String, i32)]) -> Verdict {
    let detail = results
        .iter()
        .map(|(name, code)| format!("{name}={code}"))
        .collect::<Vec<_>>()
        .join(" ");
    let code = [VIOLATION, NOT_MEASURED, NOTHING_JUDGED]
        .into_iter()
        .find(|wanted| results.iter().any(|(_, code)| code == wanted))
        .unwrap_or(CONFORMS);
    Verdict::new(code, format!("shapes: {detail}"))
}

fn shape_name(shape: &Path) -> String {
    shape
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Sorted `*.yaml` files in `dir`.
fn shape_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("cannot read shapes directory {}: {e}", dir.display()))?;
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().is_some_and(|ext| ext == "yaml") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// Writes the facts as N-Triples to a fresh file under the system temp dir.
fn write_facts(command_facts: &[shell::CommandFact]) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let path = std::env::temp_dir().join(format!(
        "forjar-agent-facts-{}-{nanos}.nt",
        std::process::id()
    ));
    fs::write(&path, facts::to_ntriples(command_facts))
        .map_err(|e| format!("cannot write facts {}: {e}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests;
