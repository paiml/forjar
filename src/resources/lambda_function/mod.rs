//! `lambda_function` handlers. W08a declares and validates the type only, so every
//! generator refuses by name with a non-zero exit. W08b (#1659) and W08c (#1660)
//! replace these.

use crate::core::types::Resource;

#[cfg(test)]
mod tests;

const REFUSAL: &str = "echo 'REFUSED: lambda_function is not implemented yet (W08b/W08c)' >&2";

/// Not implemented. Exit 1, never 2: `forjar check` counts exit 2 as a passing skip.
pub fn check_script(_resource: &Resource) -> String {
    format!("{REFUSAL}; exit 1")
}

/// Not implemented.
pub fn state_query_script(_resource: &Resource) -> String {
    format!("{REFUSAL}; exit 1")
}

/// Not implemented.
pub fn apply_script(_resource: &Resource) -> String {
    format!("{REFUSAL}; exit 1")
}
