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

/// Validate a `gate` resource.
pub(super) fn validate_gate(id: &str, r: &Resource, errors: &mut Vec<ValidationError>) {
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
/// from a later release step, and skipping it would read as converged.
pub fn refuse_unrun_gates(config: &ForjarConfig) -> Result<(), ForjarError> {
    match config
        .resources
        .iter()
        .find(|(_, r)| r.resource_type == ResourceType::Gate)
    {
        Some((id, _)) => Err(ForjarError::validation(format!(
            "resource '{id}' (gate): the gate kind runs from a later release step; \
             plan, apply and drift refuse it until then"
        ))),
        None => Ok(()),
    }
}
