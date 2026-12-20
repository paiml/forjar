//! `forjar history --resource <NAME>` — per-resource change history.
//!
//! Split out of `history.rs` so both modules stay small.
//!
//! Dogfood #208 (`history-resource-filter-claims-no-event-logs`): this used to
//! read `state/events/*.jsonl`, a directory forjar never writes, and reported
//! "No event logs found." at rc=0 while `state/<machine>/events.jsonl` held the
//! resource's events all along.

use super::helpers::*;
use crate::core::types;
use std::path::Path;

// FJ-357: Show change history for a specific resource
/// Extract the `resource` field of a provenance event, if it has one.
///
/// Dogfood #208 (history-resource-filter-claims-no-event-logs): matching with
/// `line.contains(resource)` would also match a resource name appearing inside
/// an error string or a hash. Compare the typed field instead.
pub(crate) fn event_resource(event: &types::ProvenanceEvent) -> Option<&str> {
    match event {
        types::ProvenanceEvent::ResourceStarted { resource, .. }
        | types::ProvenanceEvent::ResourceConverged { resource, .. }
        | types::ProvenanceEvent::ResourceFailed { resource, .. }
        | types::ProvenanceEvent::DriftDetected { resource, .. }
        | types::ProvenanceEvent::SecretAccessed { resource, .. } => Some(resource.as_str()),
        _ => None,
    }
}

/// Collect this resource's events from every machine's `events.jsonl`.
///
/// Dogfood #208: this used to read `state/events/*.jsonl` — a directory forjar
/// never writes — so `history --resource <name>` printed "No event logs found."
/// at rc=0 even when `state/<machine>/events.jsonl` held that resource's
/// events. Read the machine event logs that `history` itself already reads.
pub(crate) fn collect_resource_events(
    state_dir: &Path,
    machine_filter: Option<&str>,
    resource: &str,
) -> Result<Vec<types::TimestampedEvent>, String> {
    let mut entries = super::history::load_machine_events(state_dir, machine_filter)?;
    entries.retain(|te| event_resource(&te.event) == Some(resource));
    Ok(entries)
}

pub(crate) fn cmd_history_resource(
    state_dir: &Path,
    machine_filter: Option<&str>,
    resource: &str,
    limit: usize,
    json: bool,
) -> Result<(), String> {
    if !state_dir.exists() {
        return Err(format!(
            "state directory {} does not exist — run `forjar apply` first",
            state_dir.display()
        ));
    }

    let mut entries = collect_resource_events(state_dir, machine_filter, resource)?;

    entries.sort_by(|a, b| a.ts.cmp(&b.ts));
    if entries.len() > limit {
        entries = entries.split_off(entries.len() - limit);
    }

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&entries).map_err(|e| format!("JSON error: {e}"))?
        );
    } else {
        println!("History for resource '{}':\n", bold(resource));
        if entries.is_empty() {
            println!("  (no events found)");
        } else {
            for entry in &entries {
                println!("  {} {}", entry.ts, describe_resource_event(&entry.event));
            }
        }
    }

    Ok(())
}

/// One-line description of a resource-scoped provenance event.
fn describe_resource_event(event: &types::ProvenanceEvent) -> String {
    match event {
        types::ProvenanceEvent::ResourceStarted {
            machine, action, ..
        } => format!("started   {machine} ({action})"),
        types::ProvenanceEvent::ResourceConverged {
            machine,
            duration_seconds,
            hash,
            ..
        } => format!("converged {machine} ({duration_seconds:.3}s, {hash})"),
        types::ProvenanceEvent::ResourceFailed { machine, error, .. } => {
            format!("FAILED    {machine} — {error}")
        }
        types::ProvenanceEvent::DriftDetected {
            machine,
            expected_hash,
            actual_hash,
            ..
        } => format!("drift     {machine} (expected {expected_hash}, actual {actual_hash})"),
        other => format!("{other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::ProvenanceEvent as E;

    #[test]
    fn started_line_names_the_machine_and_the_action() {
        let create = E::ResourceStarted {
            machine: "web-1".into(),
            resource: "nginx".into(),
            action: "create".into(),
        };
        assert_eq!(describe_resource_event(&create), "started   web-1 (create)");
        let update = E::ResourceStarted {
            machine: "db-2".into(),
            resource: "pg".into(),
            action: "update".into(),
        };
        assert_eq!(describe_resource_event(&update), "started   db-2 (update)");
    }

    #[test]
    fn converged_line_prints_the_duration_to_three_decimal_places() {
        let slow = E::ResourceConverged {
            machine: "web-1".into(),
            resource: "nginx".into(),
            duration_seconds: 2.5,
            hash: "h1".into(),
            previous_hash: None,
        };
        assert_eq!(
            describe_resource_event(&slow),
            "converged web-1 (2.500s, h1)"
        );
        let fast = E::ResourceConverged {
            machine: "db-2".into(),
            resource: "pg".into(),
            duration_seconds: 0.125,
            hash: "h2".into(),
            previous_hash: Some("h0".into()),
        };
        assert_eq!(
            describe_resource_event(&fast),
            "converged db-2 (0.125s, h2)"
        );
    }

    #[test]
    fn failed_line_carries_the_error_text() {
        let e = E::ResourceFailed {
            machine: "web-1".into(),
            resource: "nginx".into(),
            error: "exit 1".into(),
        };
        assert_eq!(describe_resource_event(&e), "FAILED    web-1 — exit 1");
    }

    #[test]
    fn drift_line_puts_the_expected_hash_before_the_actual_one() {
        let first = E::DriftDetected {
            machine: "web-1".into(),
            resource: "nginx".into(),
            expected_hash: "aaa".into(),
            actual_hash: "bbb".into(),
        };
        assert_eq!(
            describe_resource_event(&first),
            "drift     web-1 (expected aaa, actual bbb)"
        );
        let second = E::DriftDetected {
            machine: "db-2".into(),
            resource: "pg".into(),
            expected_hash: "ccc".into(),
            actual_hash: "ddd".into(),
        };
        assert_eq!(
            describe_resource_event(&second),
            "drift     db-2 (expected ccc, actual ddd)"
        );
    }

    #[test]
    fn other_events_fall_back_to_their_debug_form_under_the_variant_name() {
        let e = E::RollbackTriggered {
            environment: "prod".into(),
            failed_step: 3,
            reason: "health".into(),
        };
        assert!(describe_resource_event(&e).starts_with("RollbackTriggered"));
    }
}
