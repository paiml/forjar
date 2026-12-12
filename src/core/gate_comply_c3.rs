//! `gate comply` rule C3 (forjar#1901): one predicate, at least one unmeasured case.
//! Pure: it inspects the predicate count and the case list and never does I/O.

use crate::core::error::ForjarError;
use crate::core::gate_proof::Case;

/// C3: a gate has exactly one predicate and at least one unmeasured case. The
/// predicate count is checked first.
pub fn check_c3(predicates: usize, cases: &[Case]) -> Result<(), ForjarError> {
    if predicates != 1 {
        let msg = format!("C3: a gate has exactly one predicate, found {predicates}");
        return Err(ForjarError::validation(msg));
    }
    if !cases.contains(&Case::Unmeasured) {
        let msg = "C3: a gate needs at least one unmeasured case".to_string();
        return Err(ForjarError::validation(msg));
    }
    Ok(())
}
