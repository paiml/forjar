//! Runs `pv shape-validate` on one shapes file and one facts file.

use std::path::Path;
use std::process::{Command, Stdio};

/// What `pv` reported: its exit code (`None` when killed by a signal) and its output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PvRun {
    pub code: Option<i32>,
    pub output: String,
}

/// Spawns `pv shape-validate --shapes <shapes> <data>`. Fails only when the
/// binary cannot be started.
pub fn shape_validate(pv: &Path, shapes: &Path, data: &Path) -> Result<PvRun, String> {
    let out = Command::new(pv)
        .arg("shape-validate")
        .arg("--shapes")
        .arg(shapes)
        .arg(data)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {}: {e}", pv.display()))?;
    let mut output = String::from_utf8_lossy(&out.stdout).into_owned();
    output.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok(PvRun {
        code: out.status.code(),
        output: output.trim().to_string(),
    })
}
