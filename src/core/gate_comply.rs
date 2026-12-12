//! `gate comply`, slice 1 (forjar#1901): rule C1 and the exit code.
//!
//! Structure only: this reads a parsed `Resource`. It never runs a gate and
//! never touches the disk. A result is `Ok` for pass or `Err` with the reason
//! the rule failed.

use crate::core::types::{Resource, ResourceType};
use serde_yaml_ng::Value;

/// C1: a forjar `gate` resource names exactly one contract, as one path string.
pub fn check_c1(r: &Resource) -> Result<(), &'static str> {
    match (&r.resource_type, &r.contract) {
        (ResourceType::Gate, Some(Value::String(_))) => Ok(()),
        (ResourceType::Gate, None) => Err("no contract; name exactly one contract file"),
        (ResourceType::Gate, Some(Value::Sequence(_))) => {
            Err("contract is a list; name exactly one")
        }
        (ResourceType::Gate, Some(_)) => Err("contract must be one path string"),
        _ => Err("not a gate resource"),
    }
}

/// Exit code for a run over `results` (one per gate and rule): 1 if any rule
/// failed, 2 if there are no results (an empty run is not a pass), else 0.
pub fn exit_code(results: &[Result<(), &'static str>]) -> i32 {
    if results.iter().any(Result::is_err) {
        1
    } else if results.is_empty() {
        2
    } else {
        0
    }
}
