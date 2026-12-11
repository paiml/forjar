//! `gate` resource kind, slice 1: schema and `validate` rules only.
//!
//! A gate names one contract file and one committed script. Running it is a
//! later step, so `plan`, `apply` and `drift` refuse it here.

use super::*;
use crate::core::error::ForjarError;
use serde_yaml_ng::Value;
use std::path::{Component, Path};

fn push(errors: &mut Vec<ValidationError>, id: &str, rule: String) {
    errors.push(ValidationError {
        message: format!("resource '{id}' (gate): {rule}"),
    });
}

fn is_repo_relative(p: &str) -> bool {
    let path = Path::new(p);
    !p.is_empty() && !path.is_absolute() && !path.components().any(|c| c == Component::ParentDir)
}

fn check_path(errors: &mut Vec<ValidationError>, id: &str, field: &str, p: &str) {
    if !is_repo_relative(p) {
        push(
            errors,
            id,
            format!("{field} path '{p}' is empty, absolute or contains '..'"),
        );
    }
}

/// Fields a gate may carry; every other `Resource` field belongs to another kind.
const GATE_FIELDS: [&str; 5] = ["type", "machine", "depends_on", "contract", "script"];

fn field_map(r: &Resource) -> serde_yaml_ng::Mapping {
    let value = serde_yaml_ng::to_value(r).ok();
    value
        .and_then(|v| v.as_mapping().cloned())
        .unwrap_or_default()
}

/// Fields set away from a bare gate that are not the gate's own, taken from
/// the serialised `Resource` schema so a new field is covered without an edit.
fn foreign_fields(r: &Resource) -> Vec<String> {
    let bare: Resource = serde_yaml_ng::from_str("type: gate").unwrap_or_default();
    let base = field_map(&bare);
    let mut out = Vec::new();
    for (k, v) in field_map(r) {
        let name = k.as_str().unwrap_or_default();
        if !GATE_FIELDS.contains(&name) && base.get(&k) != Some(&v) {
            out.push(name.to_string());
        }
    }
    out
}

#[derive(serde::Deserialize)]
struct ContractId {
    id: String,
}

fn check_contract_file(base: &Path, id: &str, p: &str, errors: &mut Vec<ValidationError>) {
    let Ok(text) = std::fs::read_to_string(base.join(p)) else {
        return push(
            errors,
            id,
            format!("contract file '{p}' is missing or unreadable"),
        );
    };
    match serde_yaml_ng::from_str::<ContractId>(&text) {
        Ok(c) if c.id != id => push(
            errors,
            id,
            format!("resource key differs from contract id '{}'", c.id),
        ),
        Ok(_) => {}
        Err(_) => push(
            errors,
            id,
            format!("contract file '{p}' has no readable id"),
        ),
    }
}

/// The file rules, for every gate in `config`. `base` is the directory of the
/// config file, so a contract is found wherever `validate` is run from.
pub(super) fn validate_gate_files(base: &Path, config: &ForjarConfig) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    for (id, r) in &config.resources {
        match (&r.resource_type, &r.contract) {
            (ResourceType::Gate, Some(Value::String(p))) if is_repo_relative(p) => {
                check_contract_file(base, id, p, &mut errors);
            }
            _ => {}
        }
    }
    errors
}

/// Validate a `gate` resource's own fields (no file access).
pub(super) fn validate_gate(id: &str, r: &Resource, errors: &mut Vec<ValidationError>) {
    let foreign = foreign_fields(r);
    if !foreign.is_empty() {
        let list = foreign.join(", ");
        push(
            errors,
            id,
            format!("carries fields that belong to another kind: {list}"),
        );
    }
    match &r.contract {
        None => push(
            errors,
            id,
            "no contract; name exactly one contract file".into(),
        ),
        Some(Value::Sequence(_)) => push(errors, id, "contract is a list; name exactly one".into()),
        Some(Value::String(p)) => check_path(errors, id, "contract", p),
        Some(_) => push(errors, id, "contract must be one path string".into()),
    }
    match r.script.as_deref() {
        None => push(errors, id, "no script; name the committed script".into()),
        Some(p) => check_path(errors, id, "script", p),
    }
}

/// `plan`, `apply` and `drift` refuse a config holding a gate: the kind runs
/// from a later release step, and skipping it would read as converged. Actions
/// (#1923) share the rule: their runner lands in a later slice.
pub fn refuse_unrun_gates(config: &ForjarConfig) -> Result<(), ForjarError> {
    match config
        .resources
        .iter()
        .find(|(_, r)| matches!(r.resource_type, ResourceType::Gate | ResourceType::Action))
    {
        Some((id, r)) => {
            let kind = &r.resource_type;
            Err(ForjarError::validation(format!(
                "resource '{id}' ({kind}): the {kind} kind runs from a later release step; \
                 plan, apply and drift refuse it until then"
            )))
        }
        None => Ok(()),
    }
}
