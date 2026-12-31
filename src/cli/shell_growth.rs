//! `forjar shell-growth`: exit 0 pass, 1 refused, 2 not measured.
//!
//! `contracts/shell-growth-v1.yaml`.

use super::commands::ShellGrowthArgs;
use crate::core::error::ForjarError;
use crate::core::shell_growth::{measure, Measured, Refused};
use serde_json::{json, Value};
use std::io::Write;

pub(crate) fn cmd_shell_growth(args: &ShellGrowthArgs) -> Result<(), ForjarError> {
    let measured = measure(&args.repo, &args.base, &args.head)
        .map_err(|why| ForjarError::partial(format!("shell-growth: not measured: {why}")))?;
    let printed = if args.json {
        format!("{:#}\n", facts(&measured))
    } else {
        lines(&measured)
    };
    std::io::stdout()
        .write_all(printed.as_bytes())
        .map_err(|e| ForjarError::partial(format!("shell-growth: not printed: {e}")))?;
    if measured.report.passes() {
        return Ok(());
    }
    Err(ForjarError::other("shell-growth: refused"))
}

/// A path for a reader: quoted, so a newline or tab in a name stays on one line.
fn shown(path: &[u8]) -> String {
    format!("{:?}", String::from_utf8_lossy(path))
}

fn refused_line(r: &Refused) -> String {
    let (path, lines) = (shown(&r.path), r.lines);
    match &r.from {
        Some((old, was)) => format!(
            "refused: {path} was renamed from {} and grew from {was} to {lines} lines\n",
            shown(old)
        ),
        None => format!("refused: {path} is a new bash file ({lines} lines)\n"),
    }
}

fn verdict(m: &Measured) -> &'static str {
    if m.report.passes() {
        "pass"
    } else {
        "refused"
    }
}

fn lines(m: &Measured) -> String {
    let r = &m.report;
    let mut out: String = r.refused.iter().map(refused_line).collect();
    if r.grown() > 0 {
        out += &format!("refused: bash lines grew by {}\n", r.grown());
    }
    out + &format!(
        "shell-growth {}: {} bash lines in {} files at the merge base, {} in {} at head\n",
        verdict(m),
        r.base_lines,
        r.base_files,
        r.head_lines,
        r.head_files
    )
}

fn facts(m: &Measured) -> Value {
    let r = &m.report;
    let refused: Vec<Value> = r
        .refused
        .iter()
        .map(|f| {
            json!({
                "path": String::from_utf8_lossy(&f.path),
                "lines": f.lines,
                "renamed_from": f.from.as_ref().map(|(old, _)| String::from_utf8_lossy(old)),
                "lines_before": f.from.as_ref().map(|(_, was)| was),
            })
        })
        .collect();
    json!({
        "verdict": verdict(m),
        "merge_base": m.merge_base,
        "head": m.head,
        "base": { "lines": r.base_lines, "files": r.base_files },
        "at_head": { "lines": r.head_lines, "files": r.head_files },
        "grown_lines": r.grown(),
        "refused": refused,
    })
}
