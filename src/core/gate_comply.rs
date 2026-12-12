//! `gate comply`, slice 1 (forjar#1901): rule C1 and the exit code.
//!
//! Structure only: this reads a parsed `Resource`. It never runs a gate and
//! never touches the disk. A result is `Ok` for pass or `Err` with the reason
//! the rule failed.

use std::collections::{HashMap, HashSet};

use crate::core::action_guard::{may_run, Refusal};
use crate::core::error::ForjarError;
use crate::core::types::{ForjarConfig, Resource, ResourceType};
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

/// C1 over every gate in `config`, as `(id, result)` pairs. `resources` is an
/// `IndexMap`, so pairs come in file order. Non-gate resources are skipped.
/// Pure: no I/O.
pub fn check_c1_all(config: &ForjarConfig) -> Vec<(String, Result<(), &'static str>)> {
    config
        .resources
        .iter()
        .filter(|(_, r)| r.resource_type == ResourceType::Gate)
        .map(|(id, r)| (id.clone(), check_c1(r)))
        .collect()
}

/// C2: the committed script is byte-for-byte a fresh generation of it.
/// `committed` is `None` when the script is absent. On a difference the error
/// names the 1-based first line that differs; a line present on only one side
/// counts as differing.
pub fn check_c2(committed: Option<&str>, fresh: &str) -> Result<(), ForjarError> {
    let Some(committed) = committed else {
        return Err(ForjarError::validation("C2: committed script is absent"));
    };
    let mut a = committed.split_inclusive('\n');
    let mut b = fresh.split_inclusive('\n');
    for line in 1usize.. {
        match (a.next(), b.next()) {
            (None, None) => return Ok(()),
            (x, y) if x == y => {}
            _ => {
                return Err(ForjarError::validation(format!(
                    "C2: committed script differs from a fresh generation at line {line}"
                )));
            }
        }
    }
    unreachable!("the range is unbounded")
}

/// C5: every `action` resource names at least one gate in `depends_on`. A
/// non-action is not checked. The first offender in file order is named.
pub fn check_c5(config: &ForjarConfig) -> Result<(), ForjarError> {
    let gates: HashSet<String> = config
        .resources
        .iter()
        .filter(|(_, r)| r.resource_type == ResourceType::Gate)
        .map(|(id, _)| id.clone())
        .collect();
    for (id, r) in &config.resources {
        if r.resource_type != ResourceType::Action {
            continue;
        }
        // Only "no gate among depends_on" breaks C5; a guarding gate passes
        // whatever its verdict, so the verdict map is empty here.
        if let Err(Refusal::NoGate) = may_run(&r.depends_on, &gates, &HashMap::new()) {
            return Err(ForjarError::validation(format!(
                "C5: action '{id}' has no gate in depends_on; name at least one gate"
            )));
        }
    }
    Ok(())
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
