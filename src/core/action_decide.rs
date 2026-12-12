//! `action` kind: decide whether one action may run, from the gates in its
//! config (forjar#2024, under #1900).
//!
//! Pure: it reads the config and a caller-supplied map of the latest verdict
//! per gate, and returns the decision of [`may_run`]. It runs nothing and
//! touches no disk.

use std::collections::{HashMap, HashSet};

use crate::core::action_guard::{may_run, Refusal};
use crate::core::error::ForjarError;
use crate::core::gate_run::Outcome;
use crate::core::types::{ForjarConfig, ResourceType};

/// Decide whether the action `action_id` may run, given the latest verdict of
/// each gate in `verdicts`.
///
/// The outer `Err` means `action_id` names no `action` resource in `config`.
/// The inner `Err` is the refusal from [`may_run`]. A gate with no entry in
/// `verdicts` reads UNMEASURED.
pub fn decide(
    config: &ForjarConfig,
    action_id: &str,
    verdicts: &HashMap<String, Outcome>,
) -> Result<Result<(), Refusal>, ForjarError> {
    let action = config
        .resources
        .get(action_id)
        .filter(|r| r.resource_type == ResourceType::Action)
        .ok_or_else(|| {
            ForjarError::validation(format!(
                "action_decide: '{action_id}' is not an action resource"
            ))
        })?;
    let gates: HashSet<String> = config
        .resources
        .iter()
        .filter(|(_, r)| r.resource_type == ResourceType::Gate)
        .map(|(id, _)| id.clone())
        .collect();
    Ok(may_run(&action.depends_on, &gates, verdicts))
}
