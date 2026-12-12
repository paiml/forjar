//! `gate prove` falsifier (forjar#1984): replace exactly one whole line.

use crate::core::error::ForjarError;

/// Splits `target` into lines and finds the index of the one line equal to
/// `old_line`. Fails when `old_line` is empty or matches zero or several lines.
fn locate<'a>(target: &'a str, old_line: &str) -> Result<(Vec<&'a str>, usize), ForjarError> {
    if old_line.is_empty() {
        return Err(ForjarError::validation("falsifier old line is empty"));
    }
    let lines: Vec<&str> = target.split('\n').collect();
    let hits: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| **line == old_line)
        .map(|(i, _)| i)
        .collect();
    match hits.as_slice() {
        [] => Err(ForjarError::validation(
            "falsifier does not apply: line not found",
        )),
        [at] => Ok((lines, *at)),
        many => Err(ForjarError::validation(format!(
            "falsifier ambiguous: {} matches",
            many.len()
        ))),
    }
}

/// Replaces the one line of `target` equal to `old_line` with `new_line`.
/// Lines split on `'\n'` (a trailing newline is kept; `\r` belongs to its line).
/// Matching is exact: no trim, pattern or case folding.
///
/// # Errors
///
/// Fails when `old_line` is empty or does not match exactly one line.
pub fn apply_falsifier(
    target: &str,
    old_line: &str,
    new_line: &str,
) -> Result<String, ForjarError> {
    let (mut lines, at) = locate(target, old_line)?;
    lines[at] = new_line;
    Ok(lines.join("\n"))
}

/// Unified diff of the one line that `apply_falsifier` replaces: a hunk header
/// naming its 1-based line number and the row count on each side, then one
/// `-` row per old row and one `+` row per new row. A multi-line `new_line`
/// yields one `+` row per line. An identical replacement changes nothing, so
/// its diff is empty. When the replaced line is the last one and the target
/// has no final newline, each side ends with `\ No newline at end of file`,
/// as `diff -u` writes it: `apply_falsifier` ends its output the same way.
///
/// # Errors
///
/// Fails exactly when [`apply_falsifier`] does, and then carries no diff text.
pub fn falsifier_diff(target: &str, old_line: &str, new_line: &str) -> Result<String, ForjarError> {
    let (lines, at) = locate(target, old_line)?;
    if old_line == new_line {
        return Ok(String::new());
    }
    let old_rows: Vec<&str> = old_line.split('\n').collect();
    let new_rows: Vec<&str> = new_line.split('\n').collect();
    let start = at + 1;
    let unterminated = at + 1 == lines.len();
    let mut diff = format!(
        "@@ -{start},{} +{start},{} @@\n",
        old_rows.len(),
        new_rows.len()
    );
    for (sign, side) in [('-', &old_rows), ('+', &new_rows)] {
        for row in side {
            diff.push_str(&format!("{sign}{row}\n"));
        }
        if unterminated {
            diff.push_str("\\ No newline at end of file\n");
        }
    }
    Ok(diff)
}
