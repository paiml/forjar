//! `action` resource kind, slice 1: validate rules only (#1923).
//!
//! An action is a work step that changes something. It reports no verdict and
//! must be guarded: at least one `depends_on` entry has to name a `gate`.

use super::*;

/// Refuse every `action` whose `depends_on` names no `gate` resource.
pub(super) fn validate_action_guards(config: &ForjarConfig, errors: &mut Vec<ValidationError>) {
    for (id, r) in &config.resources {
        if r.resource_type != ResourceType::Action {
            continue;
        }
        let guarded = r.depends_on.iter().any(|dep| {
            config
                .resources
                .get(dep)
                .is_some_and(|d| d.resource_type == ResourceType::Gate)
        });
        if !guarded {
            let rule = if r.depends_on.is_empty() {
                "no depends_on; name at least one gate"
            } else {
                "depends_on names no gate"
            };
            errors.push(ValidationError {
                message: format!("resource '{id}' (action): {rule}"),
            });
        }
    }
}
