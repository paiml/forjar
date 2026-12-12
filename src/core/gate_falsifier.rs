//! `gate prove` falsifier (forjar#1984): replace exactly one whole line.

use crate::core::error::ForjarError;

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
        [at] => {
            let mut out = lines;
            out[*at] = new_line;
            Ok(out.join("\n"))
        }
        many => Err(ForjarError::validation(format!(
            "falsifier ambiguous: {} matches",
            many.len()
        ))),
    }
}
