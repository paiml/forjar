//! PMAT-564: the decline a drift run owes when it inspected none of what it
//! was asked about. Split out of `drift.rs`, which the function took past the
//! 500-line file-health limit (485 -> 549).

use super::drift::DriftScan;
use crate::core::types;

/// PMAT-564 (forjar#564, paiml/infra#605): decline when the run inspected
/// zero of the resources the config declares for the machines it scanned.
///
/// Measured on yoga under 1.30.0: `drift -f forjar-ephemeral.yaml` inspected
/// 0 of the 10 resources that manifest declares, graded two files from a
/// manifest it was not given, printed `Drift detected: 2 resource(s)` and
/// exited 0. Zero coverage of the question is not an answer to it — the
/// forjar#488 shape and the fleet's "0 violations over 0 files" signature.
/// Exit 2 is `decline`; the message names the count and, when every declared
/// resource was skipped for want of a lock entry, says so.
pub(super) fn decline_on_empty_scope(
    cfg: &types::ForjarConfig,
    scan: &DriftScan,
) -> Result<(), String> {
    let scanned: Vec<&str> = scan
        .censuses
        .iter()
        .filter_map(|c| c["machine"].as_str())
        .collect();
    let declared = cfg
        .resources
        .iter()
        .filter(|(_, r)| r.resource_type != types::ResourceType::Recipe)
        .filter(|(_, r)| r.machine.iter().any(|m| scanned.contains(&m)))
        .count();
    let inspected: u64 = scan
        .censuses
        .iter()
        .filter_map(|c| c["inspected"].as_u64())
        .sum();
    // forjar#549: an UNMEASURED resource was asked about and did not answer.
    // That is its own verdict (exit 4), and it outranks a decline: the
    // question was put. A decline is for a run that put no question at all.
    if declared == 0 || inspected > 0 || scan.total_unmeasured > 0 {
        return Ok(());
    }
    let reasons: std::collections::BTreeSet<String> = scan
        .censuses
        .iter()
        .filter_map(|c| c["skipped_by_reason"].as_object())
        .flat_map(|o| o.keys().cloned())
        .filter(|k| k != "in the lock, not in the config")
        .collect();
    let lock_only = !reasons.is_empty()
        && reasons.iter().all(|k| {
            k.starts_with("declared here, absent from the lock") || k.starts_with("no lock")
        });
    let why = if lock_only {
        "no lock holds them".to_string()
    } else {
        format!(
            "skipped: {}",
            reasons.into_iter().collect::<Vec<_>>().join(", ")
        )
    };
    Err(crate::core::error::ForjarError::partial(format!(
        "{} {declared} declared; {why}",
        crate::core::error::DRIFT_DECLINED_MARKER
    ))
    .into_untyped())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `(resource id, machine)` pairs; machines `box` and `other` are declared.
    fn config(resources: &[(&str, &str)]) -> types::ForjarConfig {
        let mut yaml = String::from(
            "version: \"1.0\"\nname: t\nmachines:\n  box:\n    hostname: box\n    addr: 127.0.0.1\n  other:\n    hostname: other\n    addr: 127.0.0.2\nresources:\n",
        );
        for (id, machine) in resources {
            yaml.push_str(&format!(
                "  {id}:\n    type: file\n    machine: {machine}\n    path: /srv/media/{id}\n    content: x\n"
            ));
        }
        serde_yaml_ng::from_str(&yaml).unwrap()
    }

    fn census(machine: &str, inspected: u64, reasons: serde_json::Value) -> serde_json::Value {
        json!({ "machine": machine, "inspected": inspected, "skipped_by_reason": reasons })
    }

    fn scan(censuses: Vec<serde_json::Value>, total_unmeasured: usize) -> DriftScan {
        DriftScan {
            censuses,
            total_unmeasured,
            ..Default::default()
        }
    }

    #[test]
    fn missing_locks_decline_and_the_message_counts_the_declared_resources() {
        let two = config(&[("a", "box"), ("b", "box")]);
        let s = scan(vec![census("box", 0, json!({ "no lock": 2 }))], 0);
        let e = decline_on_empty_scope(&two, &s).unwrap_err();
        assert!(e.contains("2 declared; no lock holds them"), "{e}");

        let one = config(&[("a", "box")]);
        let e = decline_on_empty_scope(&one, &s).unwrap_err();
        assert!(e.contains("1 declared; no lock holds them"), "{e}");
    }

    #[test]
    fn other_skip_reasons_are_listed_sorted_and_the_config_only_reason_is_dropped() {
        let cfg = config(&[("a", "box")]);
        let s = scan(
            vec![census(
                "box",
                0,
                json!({
                    "unreachable": 1,
                    "absent": 1,
                    "in the lock, not in the config": 3
                }),
            )],
            0,
        );
        let e = decline_on_empty_scope(&cfg, &s).unwrap_err();
        assert!(
            e.ends_with("1 declared; skipped: absent, unreachable"),
            "{e}"
        );
    }

    #[test]
    fn a_lock_only_mix_of_reasons_says_no_lock_holds_them() {
        let cfg = config(&[("a", "box")]);
        let s = scan(
            vec![census(
                "box",
                0,
                json!({
                    "declared here, absent from the lock": 1,
                    "no lock": 1
                }),
            )],
            0,
        );
        let e = decline_on_empty_scope(&cfg, &s).unwrap_err();
        assert!(e.ends_with("1 declared; no lock holds them"), "{e}");
    }

    #[test]
    fn one_other_reason_among_lock_reasons_lists_every_reason() {
        let cfg = config(&[("a", "box")]);
        let s = scan(
            vec![census("box", 0, json!({ "no lock": 1, "unreachable": 1 }))],
            0,
        );
        let e = decline_on_empty_scope(&cfg, &s).unwrap_err();
        assert!(
            e.ends_with("1 declared; skipped: no lock, unreachable"),
            "{e}"
        );
    }

    #[test]
    fn no_skip_reason_at_all_lists_an_empty_reason_set() {
        let cfg = config(&[("a", "box")]);
        let s = scan(vec![census("box", 0, json!({}))], 0);
        let e = decline_on_empty_scope(&cfg, &s).unwrap_err();
        assert!(e.ends_with("1 declared; skipped: "), "{e}");
    }

    #[test]
    fn one_inspected_resource_is_enough_to_not_decline() {
        let cfg = config(&[("a", "box"), ("b", "box")]);
        let zero = scan(vec![census("box", 0, json!({ "no lock": 2 }))], 0);
        assert!(decline_on_empty_scope(&cfg, &zero).is_err());
        let one = scan(vec![census("box", 1, json!({ "no lock": 1 }))], 0);
        assert!(decline_on_empty_scope(&cfg, &one).is_ok());
    }

    #[test]
    fn one_unmeasured_resource_is_enough_to_not_decline() {
        let cfg = config(&[("a", "box")]);
        let none = scan(vec![census("box", 0, json!({ "no lock": 1 }))], 0);
        assert!(decline_on_empty_scope(&cfg, &none).is_err());
        let one = scan(vec![census("box", 0, json!({ "no lock": 1 }))], 1);
        assert!(decline_on_empty_scope(&cfg, &one).is_ok());
        let three = scan(vec![census("box", 0, json!({ "no lock": 1 }))], 3);
        assert!(decline_on_empty_scope(&cfg, &three).is_ok());
    }

    #[test]
    fn no_declared_resource_on_a_scanned_machine_is_not_declined() {
        let cfg = config(&[("a", "other")]);
        let s = scan(vec![census("box", 0, json!({ "no lock": 1 }))], 0);
        assert!(decline_on_empty_scope(&cfg, &s).is_ok());
    }
}
