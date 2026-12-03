//! FJ-SERVERLESS-001 W01: parse-time check of neutral resource declarations.
//!
//! Each neutral resource's `fn_*`, `queue_*`, `wf_*`, `identity_*` and `log_*`
//! keys are checked against that type's spec struct (`deny_unknown_fields`).
//! A key that belongs to another type, or a misspelt key, is refused by name.
//! Neutral keys on any other resource type are refused too.

use super::*;
use crate::core::types::neutral_types::{
    is_neutral_key, FunctionSpec, LogSinkSpec, QueueSpec, ServiceIdentitySpec, WorkflowSpec,
};

/// Deserialize a resource's neutral keys into the spec struct for its type.
fn check_as<T: serde::de::DeserializeOwned>(keys: serde_yaml_ng::Mapping) -> Result<(), String> {
    serde_yaml_ng::from_value::<T>(serde_yaml_ng::Value::Mapping(keys))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Check every neutral resource in a raw config. Returns one error per bad resource.
pub(super) fn check_neutral_specs(yaml: &str) -> Vec<ValidationError> {
    let Ok(value) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(yaml) else {
        return Vec::new();
    };
    let Some(resources) = value.get("resources").and_then(|r| r.as_mapping()) else {
        return Vec::new();
    };
    let mut errors = Vec::new();
    for (id, res) in resources {
        let id = id.as_str().unwrap_or("?");
        let Some(map) = res.as_mapping() else {
            continue;
        };
        let mut keys = serde_yaml_ng::Mapping::new();
        for (k, v) in map {
            if k.as_str().is_some_and(is_neutral_key) {
                keys.insert(k.clone(), v.clone());
            }
        }
        if keys.is_empty() {
            continue;
        }
        let rt = map.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let checked = match rt {
            "function" => check_as::<FunctionSpec>(keys),
            "queue" => check_as::<QueueSpec>(keys),
            "workflow" => check_as::<WorkflowSpec>(keys),
            "service_identity" => check_as::<ServiceIdentitySpec>(keys),
            "log_sink" => check_as::<LogSinkSpec>(keys),
            other => Err(format!(
                "neutral keys are only valid on neutral types, not '{other}'"
            )),
        };
        if let Err(e) = checked {
            errors.push(ValidationError {
                message: format!("resource '{id}' ({rt}): {e}"),
            });
        }
    }
    errors
}
