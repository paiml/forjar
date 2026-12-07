//! FJ-SERVERLESS-001 W01: parse-time check of neutral resource declarations.
//!
//! Each neutral resource's `fn_*`, `queue_*`, `wf_*`, `identity_*` and `log_*`
//! keys are checked against that type's spec struct (`deny_unknown_fields`).
//! A key that belongs to another type, or a misspelt key, is refused by name.
//! Neutral keys on any other resource type are refused too.

use super::ValidationError;
use crate::core::types::neutral_types::{
    is_neutral_key, FunctionSpec, LogSinkSpec, QueueSpec, ServiceIdentitySpec, WorkflowSpec,
};

/// Deserialize a resource's neutral keys into the spec struct for its type.
/// Returns `Some(message)` on refusal, `None` when valid.
fn check_as<T: serde::de::DeserializeOwned>(keys: serde_yaml_ng::Mapping) -> Option<String> {
    serde_yaml_ng::from_value::<T>(serde_yaml_ng::Value::Mapping(keys))
        .err()
        .map(|e| e.to_string())
}

/// Extract all neutral-prefixed keys from a raw resource mapping.
fn extract_neutral_keys(map: &serde_yaml_ng::Mapping) -> serde_yaml_ng::Mapping {
    let mut keys = serde_yaml_ng::Mapping::new();
    for (k, v) in map {
        if k.as_str().is_some_and(is_neutral_key) {
            keys.insert(k.clone(), v.clone());
        }
    }
    keys
}

/// Validate one resource mapping's neutral keys against its declared `type`.
///
/// Always deserializes neutral types (even with an empty key mapping) so bare
/// neutral declarations pass through the spec struct's serde validation.
pub(super) fn validate_neutral_resource(
    id: &str,
    map: &serde_yaml_ng::Mapping,
) -> Option<ValidationError> {
    let keys = extract_neutral_keys(map);
    let rt = map.get("type").and_then(|t| t.as_str()).unwrap_or("");
    let err = match rt {
        "function" => check_as::<FunctionSpec>(keys),
        "queue" => check_as::<QueueSpec>(keys),
        "workflow" => check_as::<WorkflowSpec>(keys),
        "service_identity" => check_as::<ServiceIdentitySpec>(keys),
        "log_sink" => check_as::<LogSinkSpec>(keys),
        other if !keys.is_empty() => Some(format!(
            "neutral keys are only valid on neutral types, not '{other}'"
        )),
        _ => None,
    };
    err.map(|e| ValidationError {
        message: format!("resource '{id}' ({rt}): {e}"),
    })
}

/// Check every neutral resource in a raw config. Returns one error per bad resource.
pub(super) fn check_neutral_specs(yaml: &str) -> Vec<ValidationError> {
    let Ok(value) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(yaml) else {
        return Vec::new();
    };
    let Some(resources) = value.get("resources").and_then(|r| r.as_mapping()) else {
        return Vec::new();
    };
    resources
        .iter()
        .filter_map(|(id, res)| {
            let id = id.as_str().unwrap_or("?");
            let map = res.as_mapping()?;
            validate_neutral_resource(id, map)
        })
        .collect()
}
