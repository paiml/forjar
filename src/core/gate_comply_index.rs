//! `gate comply` per-commit index check (forjar#2050, parent #1901).
//! Pure: it compares commit ids and gate ids and never reads the repo.
//! A missing, stale, or incomplete index is exit 2, never 0.

use crate::core::error::ForjarError;

/// Exit code for any failed index check. Only a current index that names
/// the gate passes, and that passes with exit 0.
pub const INDEX_EXIT_CODE: i32 = 2;

/// True when an id is empty or only whitespace. Such an id names nothing,
/// so it can never prove anything: every position that holds one fails.
fn is_blank(id: &str) -> bool {
    id.trim().is_empty()
}

/// Index check: the index must be present, at `head`, and list `gate`.
/// Checks run in order: blank HEAD, absent index, stale index, blank gate
/// id, blank entry in the index's gate list, missing gate. A blank index is
/// absent.
pub fn check_comply_index(
    index: Option<&str>,
    head: &str,
    gate: &str,
    gates: &[String],
) -> Result<(), ForjarError> {
    if is_blank(head) {
        return Err(ForjarError::validation(
            "comply index: HEAD commit is empty or blank".to_string(),
        ));
    }
    let indexed = match index {
        Some(commit) if !is_blank(commit) => commit,
        _ => {
            return Err(ForjarError::validation(
                "comply index: index absent".to_string(),
            ))
        }
    };
    if indexed != head {
        return Err(ForjarError::validation(format!(
            "comply index: index is stale (index at {indexed}, HEAD at {head})"
        )));
    }
    if is_blank(gate) {
        return Err(ForjarError::validation(
            "comply index: gate id is empty or blank".to_string(),
        ));
    }
    if gates.iter().any(|g| is_blank(g)) {
        return Err(ForjarError::validation(
            "comply index: index lists an empty or blank gate id".to_string(),
        ));
    }
    if !gates.iter().any(|g| g == gate) {
        return Err(ForjarError::validation(format!(
            "comply index: gate {gate} absent from index"
        )));
    }
    Ok(())
}

/// Process exit code for an index check result: 0 when current, else 2.
pub fn index_exit_code(result: &Result<(), ForjarError>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(_) => INDEX_EXIT_CODE,
    }
}
