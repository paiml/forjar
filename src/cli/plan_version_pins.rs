//! forjar#613: `plan` says when a versioned binary on the box is not its pin.
//!
//! The planner is lock-relative: it prints `Create` or `NoOp` for a
//! `github_release` and says nothing about the version on the box. paiml/infra
//! pinned ollama to `v0.33.2` on a box running `0.34.2`, and plan's answer gave
//! no hint that the apply would downgrade it. This pass asks the box, using the
//! same read-only probe `forjar drift` uses (`tripwire::drift::version_pin`),
//! for every versioned binary the plan covers, and prints the verdicts beside
//! the plan. It changes no action, because a plan that turned version drift into
//! `Update` would schedule the downgrade it is warning about.

use super::colors::{bold, red, yellow};
use crate::core::types::{ExecutionPlan, ForjarConfig, PlanAction};
use crate::tripwire::drift::version_pin;

/// Whether `plan` asks the box about version pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlanVersionPins {
    /// Not asked. Only for internal callers that plan without a target.
    Skip,
    /// Ask the live binary, and (unless `--offline`) the latest upstream release.
    Check {
        /// Compare each pin with the repo's latest GitHub release.
        upstream: bool,
    },
}

/// One verdict row.
pub(crate) struct PinRow {
    machine: String,
    resource_id: String,
    verdict: &'static str,
    detail: String,
}

fn collect_versioned_by_machine<'a>(
    config: &ForjarConfig,
    plan: &'a ExecutionPlan,
) -> indexmap::IndexMap<&'a str, indexmap::IndexMap<String, crate::core::types::Resource>> {
    let resolved = crate::core::resolver::resolve_all(
        &config.resources,
        &config.params,
        &config.machines,
        &config.secrets,
    );
    let mut per_machine: indexmap::IndexMap<&str, indexmap::IndexMap<String, _>> =
        indexmap::IndexMap::new();
    for c in plan
        .changes
        .iter()
        .filter(|c| c.action != PlanAction::Destroy)
    {
        let Some(r) = resolved.get(&c.resource_id) else {
            continue;
        };
        if version_pin::is_versioned_binary(r) {
            per_machine
                .entry(c.machine.as_str())
                .or_default()
                .insert(c.resource_id.clone(), r.clone());
        }
    }
    per_machine
}

fn append_machine_pin_rows(
    machine_name: &str,
    machine: &crate::core::types::Machine,
    resources: &indexmap::IndexMap<String, crate::core::types::Resource>,
    upstream: bool,
    rows: &mut Vec<PinRow>,
) {
    let v = version_pin::check_version_pins(machine_name, machine, resources, upstream);
    for f in v.findings {
        rows.push(PinRow {
            machine: machine_name.to_string(),
            verdict: if f.is_unmeasured() {
                "UNMEASURED"
            } else {
                "DRIFTED"
            },
            resource_id: f.resource_id,
            detail: f.detail,
        });
    }
    for (id, why) in v.not_checked {
        rows.push(PinRow {
            machine: machine_name.to_string(),
            resource_id: id,
            verdict: "NOT CHECKED",
            detail: why,
        });
    }
}

/// Measure every versioned binary the plan covers. `None` when skipped.
pub(crate) fn measure(
    config: &ForjarConfig,
    plan: &ExecutionPlan,
    mode: PlanVersionPins,
) -> Option<Vec<PinRow>> {
    let PlanVersionPins::Check { upstream } = mode else {
        return None;
    };
    let per_machine = collect_versioned_by_machine(config, plan);
    let mut rows = Vec::new();
    for (machine_name, resources) in per_machine {
        let Some(machine) = config.machines.get(machine_name) else {
            rows.extend(resources.keys().map(|id| PinRow {
                machine: machine_name.to_string(),
                resource_id: id.clone(),
                verdict: "NOT CHECKED",
                detail: format!("machine {machine_name} is not declared, so nothing was asked"),
            }));
            continue;
        };
        append_machine_pin_rows(machine_name, machine, &resources, upstream, &mut rows);
    }
    Some(rows)
}

/// The text section. Printed iff there is something to say: a plan with no
/// versioned binaries, or with every pin matching, adds no banner.
pub(crate) fn print_text(rows: &[PinRow]) {
    if rows.is_empty() {
        return;
    }
    println!(
        "\n{}",
        bold("Version pins (live --version vs declared pin):")
    );
    for r in rows {
        let tag = match r.verdict {
            "DRIFTED" => red(r.verdict),
            _ => yellow(r.verdict),
        };
        println!("  {tag} {} ({}): {}", r.resource_id, r.machine, r.detail);
    }
}

/// The `--json` field. Always an array when measured, so `[]` means "asked,
/// all pins match" and an absent key means "not asked".
pub(crate) fn to_json(rows: &[PinRow]) -> serde_json::Value {
    serde_json::Value::Array(
        rows.iter()
            .map(|r| {
                serde_json::json!({
                    "machine": r.machine,
                    "resource_id": r.resource_id,
                    "verdict": r.verdict,
                    "detail": r.detail,
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fixture(dir: &std::path::Path, live: &str) -> (ForjarConfig, ExecutionPlan) {
        let bin = dir.join("ollama");
        std::fs::write(&bin, format!("#!/bin/sh\nprintf '%s\\n' '{live}'\n")).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let yaml = format!(
            "version: \"1.0\"\nname: t\nmachines:\n  box:\n    hostname: box\n    addr: 127.0.0.1\nresources:\n  ollama:\n    type: github_release\n    machine: box\n    repo: ollama/ollama\n    tag: v0.33.2\n    asset_pattern: '*linux-amd64*'\n    binary: ollama\n    install_dir: {}\n",
            dir.display()
        );
        let config: ForjarConfig = serde_yaml_ng::from_str(&yaml).unwrap();
        let plan = ExecutionPlan {
            name: "t".into(),
            changes: vec![crate::core::types::PlannedChange {
                resource_id: "ollama".into(),
                machine: "box".into(),
                resource_type: crate::core::types::ResourceType::GithubRelease,
                action: PlanAction::NoOp,
                description: String::new(),
            }],
            execution_order: vec!["ollama".into()],
            to_create: 0,
            to_update: 0,
            to_destroy: 0,
            unchanged: 1,
            unprobed: Vec::new(),
        };
        (config, plan)
    }

    #[test]
    fn plan_names_a_live_version_that_is_not_the_pin() {
        let dir = tempfile::tempdir().unwrap();
        let (config, plan) = fixture(dir.path(), "ollama version is 0.34.2");
        let rows = measure(&config, &plan, PlanVersionPins::Check { upstream: false }).unwrap();
        let drifted: Vec<_> = rows.iter().filter(|r| r.verdict == "DRIFTED").collect();
        assert_eq!(drifted.len(), 1);
        assert!(
            drifted[0].detail.contains("0.34.2"),
            "{}",
            drifted[0].detail
        );
        assert!(drifted[0].detail.contains("DOWNGRADE"));
        // offline: the upstream leg is disclosed, never silently dropped
        assert!(rows
            .iter()
            .any(|r| r.verdict == "NOT CHECKED" && r.detail.contains("offline")));
        let json = to_json(&rows);
        assert_eq!(json[0]["resource_id"], "ollama");
        assert_eq!(json[0]["verdict"], "DRIFTED");
        print_text(&rows);
    }

    #[test]
    fn plan_adds_nothing_when_the_pin_matches_or_the_check_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let (config, plan) = fixture(dir.path(), "ollama version is 0.33.2");
        let rows = measure(&config, &plan, PlanVersionPins::Check { upstream: false }).unwrap();
        assert!(
            rows.iter().all(|r| r.verdict != "DRIFTED"),
            "a matching pin is not drift"
        );
        assert_eq!(
            rows.len(),
            1,
            "only the offline upstream disclosure remains"
        );
        print_text(&rows);
        assert!(measure(&config, &plan, PlanVersionPins::Skip).is_none());
    }

    #[test]
    fn plan_says_not_checked_for_an_undeclared_machine() {
        let dir = tempfile::tempdir().unwrap();
        let (mut config, plan) = fixture(dir.path(), "0.33.2");
        config.machines.clear();
        let rows = measure(&config, &plan, PlanVersionPins::Check { upstream: false }).unwrap();
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|r| r.verdict == "NOT CHECKED"));
        assert!(rows[0].detail.contains("not declared"));
    }
}
