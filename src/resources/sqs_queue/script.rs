//! Script generators for `sqs_queue`. W04a: codegen is not wired yet, so every
//! generator refuses by name. W04b replaces these with the `aws sqs` shell-out.

use crate::core::types::Resource;

const NOT_YET: &str = "echo 'REFUSED: sqs_queue codegen is not implemented yet (W04b)' >&2; exit 1";

/// Not implemented in W04a.
pub fn check_script(_resource: &Resource) -> String {
    NOT_YET.to_string()
}

/// Not implemented in W04a.
pub fn state_query_script(_resource: &Resource) -> String {
    NOT_YET.to_string()
}

/// Not implemented in W04a.
pub fn apply_script(_resource: &Resource) -> String {
    NOT_YET.to_string()
}
