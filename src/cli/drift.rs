//! Drift detection.

use super::apply::*;
use super::apply_helpers::*;
use super::apply_scope::ApplyScope;
use super::colors::{red, yellow};
pub(crate) use super::drift_dry_run::cmd_drift_dry_run;
pub(super) use super::drift_dry_run::print_dry_run_report;
use super::drift_followup::{drift_verdict, DriftFollowUp};
use super::drift_lockless::scan_lockless;
use super::drift_report::{census_json, print_drift_summary, render_finding};
use super::drift_state::{collect_machine_locks, holds_no_lock};
use super::helpers::*;
use crate::core::error::ForjarError;
use crate::core::types;
use crate::tripwire::drift;
use std::path::Path;

/// How one drift scan reports itself, and how much work it may do on the host.
#[derive(Clone, Copy)]
pub(super) struct ScanOptions {
    pub(super) json: bool,
    pub(super) verbose: bool,
    pub(super) detect: drift::DriftOptions,
}

/// Check one machine for drift, accumulating into `acc` (JSON rows) or printing text.
///
/// Accumulates the drift count AND the census — forjar#380. Returning the count
/// alone is what let `No drift detected.` stand in for both "checked 62
/// resources, all clean" and "checked none of them".
fn check_machine_drift(
    state_dir: &Path,
    name: &str,
    lock: &types::StateLock,
    config: Option<&types::ForjarConfig>,
    acc: &mut DriftScan,
    scan: ScanOptions,
) {
    let ScanOptions { detect: opts, .. } = scan;
    print_machine_header(
        name,
        &format!(
            "{} resources, lock {}",
            lock.resources.len(),
            resolved_lock_path(state_dir, name).display()
        ),
        scan,
    );

    let machine = config.and_then(|c| c.machines.get(name));
    let report = match (machine, config) {
        (Some(m), Some(cfg)) => {
            // PMAT-197: resources MUST be template-resolved before they are
            // compared against live machine state. Passing raw `cfg.resources`
            // made every `{{params.*}}`-bearing resource report permanent false
            // drift; because the apply-time gate is global, that blocked every
            // targeted apply fleet-wide.
            let resolved = crate::core::resolver::resolve_all(
                &cfg.resources,
                &cfg.params,
                &cfg.machines,
                &cfg.secrets,
            );
            drift::detect_drift_full_reported(lock, m, &resolved, opts)
        }
        (Some(m), None) => drift::detect_drift_reported(lock, Some(m)),
        _ => drift::detect_drift_reported(lock, None),
    };
    report_machine_findings(name, report, acc, scan);
    if let Some(obj) = acc.censuses.last_mut().and_then(|c| c.as_object_mut()) {
        obj.insert(
            "lock".to_string(),
            serde_json::json!(resolved_lock_path(state_dir, name).display().to_string()),
        );
    }
}

/// `Checking <machine> (<scope>)...`, before the scan that may take a minute.
///
/// The scope note is what the run is about to look at — `62 resources` from a
/// lock, or `no lock — assertions only` when there is none (forjar#385). It is
/// never a bare count with no provenance, because two very different runs used
/// to print the same header.
pub(super) fn print_machine_header(name: &str, scope: &str, scan: ScanOptions) {
    if scan.verbose {
        eprintln!("Checking {name} ({scope})...");
    }
    if !scan.json {
        println!("Checking {name} ({scope})...");
    }
}

/// Print (or accumulate, under `--json`) one machine's findings and census.
///
/// Shared by the locked and lockless scans so the two cannot disagree about how
/// a verdict is rendered — the census is the thing that keeps a smaller answer
/// honest, and a second copy of this would be free to drop it.
pub(super) fn report_machine_findings(
    name: &str,
    report: drift::DriftReport,
    acc: &mut DriftScan,
    scan: ScanOptions,
) {
    let ScanOptions { json, .. } = scan;
    let drift::DriftReport { findings, census } = report;
    // forjar#549: a query the target never answered is its own verdict — not a
    // drift finding and not a clean one — so it is counted, rendered and gated
    // apart from both.
    let (unmeasured, drifted): (Vec<_>, Vec<_>) =
        findings.into_iter().partition(|f| f.is_unmeasured());

    // THE DENOMINATOR PRINTS EVERY TIME, drift or no drift. It is worth least
    // when there IS drift (the findings speak for themselves) and most when
    // there is none, which is exactly why it cannot be conditional on findings.
    if !json {
        for line in census.summary_lines() {
            println!("  {line}");
        }
    }
    acc.censuses.push(census_json(name, &census));
    acc.total_drift += drifted.len();
    acc.version_drift += drifted
        .iter()
        .filter(|f| drift::version_pin::is_version_finding(f))
        .count();
    acc.total_unmeasured += unmeasured.len();

    if drifted.is_empty() && unmeasured.is_empty() {
        if !json {
            println!("  No drift detected.");
        }
        return;
    }
    for f in &drifted {
        render_finding(name, f, red("DRIFTED"), json, &mut acc.findings);
    }
    for f in &unmeasured {
        render_finding(name, f, yellow("UNMEASURED"), json, &mut acc.unmeasured);
    }
}

/// Auto-remediate drifted resources by re-applying.
pub(crate) fn run_drift_remediation(
    config_path: &Path,
    state_dir: &Path,
    machine_filter: Option<&str>,
    total_drift: usize,
    json: bool,
    verbose: bool,
) -> Result<(), String> {
    if !json {
        println!();
        println!("Auto-remediating {total_drift} drifted resource(s)...");
    }
    cmd_apply_scoped(
        config_path,
        state_dir,
        machine_filter,
        None,  // no resource filter — force re-applies all
        None,  // no tag filter
        None,  // no group filter
        true,  // force
        false, // not dry-run
        false, // tripwire on
        &[],   // no param overrides
        false, // no auto-commit
        None,  // no timeout
        false, // no json (remediation output is text)
        verbose,
        None,  // no env_file
        None,  // no workspace
        false, // no report
        false, // no force_unlock
        None,  // no output mode
        false, // no progress
        false, // no timing
        0,     // no retry
        true,  // yes (skip prompt)
        false,
        None,  // no resource_timeout
        false, // no rollback_on_failure
        None,  // no max_parallel
        None,  // no notify,
        None,  // subset
        false, // confirm_destructive
        None,  // exclude
        false, // sequential
        None,  // telemetry_endpoint
        false, // refresh
        None,  // force_tag
        &[],
        &ApplyScope {
            unattended: true,
            ..ApplyScope::default()
        },
    )?;
    if !json {
        println!("Remediation complete.");
    }
    Ok(())
}

/// Load config for `drift`: `Some(p)` requires the file to exist (forjar#900);
/// `None` runs state-only drift with no config.
pub(super) fn load_drift_config(
    config_path: Option<&Path>,
    env_file: Option<&Path>,
) -> Result<Option<types::ForjarConfig>, String> {
    let Some(path) = config_path else {
        return Ok(None);
    };
    let mut cfg = parse_and_validate(path)?;
    crate::core::parser::refuse_unrun_gates(&cfg).map_err(ForjarError::into_message)?;
    if let Some(path) = env_file {
        load_env_params(&mut cfg, path)?;
    }
    Ok(Some(cfg))
}

/// FJ-1396: Iterate state dir machines and check each for drift.
///
/// Uses `std::thread::scope` for parallel drift detection across machines.
/// Each machine is checked in its own thread; results are aggregated.
///
/// forjar#385: an ABSENT state dir hands the run to `scan_lockless` instead of
/// killing it. There is no lock to walk, but a `type: task` observable is an
/// ASSERTION rather than a baseline, so the checks can still be executed and
/// the census can still say what went unmeasured. An UNREADABLE state dir is a
/// different fault and `machine_state_dirs` keeps it fatal.
fn scan_machines_for_drift(
    state_dir: &Path,
    machine_filter: Option<&str>,
    config: Option<&types::ForjarConfig>,
    scope: Option<&[String]>,
    scan_opts: ScanOptions,
) -> Result<DriftScan, String> {
    let machine_locks = match collect_machine_locks(state_dir, machine_filter, scope)? {
        // forjar#852: a state dir with NO lock for any machine is as lockless as
        // an absent one. Walking zero locks inspected 0 and exited 0, hiding a
        // declared pin whose live version differs. A dir that holds another
        // stack's locks is not empty: the machine this config declares simply
        // has no state yet (forjar#488), which is not an error.
        Some(locks) if !locks.is_empty() || config.is_none() || !holds_no_lock(state_dir) => locks,
        _ => return scan_lockless(state_dir, machine_filter, config, scan_opts),
    };

    let lock_files = super::drift_lock_names::resolved_lock_files(state_dir, &machine_locks);
    if machine_locks.len() <= 1 {
        let mut scan = scan_sequential(state_dir, &machine_locks, config, scan_opts)?;
        scan.lock_files = lock_files;
        return Ok(scan);
    }

    // Parallel: check each machine in its own thread
    let parts: Vec<DriftScan> = std::thread::scope(|s| {
        let handles: Vec<_> = machine_locks
            .iter()
            .map(|(name, lock)| {
                s.spawn(move || {
                    let mut part = DriftScan::default();
                    check_machine_drift(state_dir, name, lock, config, &mut part, scan_opts);
                    part
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });

    let mut scan = DriftScan {
        machines_checked: parts.len() as u32,
        ..Default::default()
    };
    for part in parts {
        scan.absorb(part);
    }
    scan.lock_files = lock_files;
    Ok(scan)
}

/// One `forjar drift` run: the verdict AND the population it was drawn from.
#[derive(Default)]
pub(super) struct DriftScan {
    pub(super) machines_checked: u32,
    pub(super) total_drift: usize,
    pub(super) findings: Vec<serde_json::Value>,
    /// forjar#549: resources whose target never answered. Counted in both
    /// output modes; rows are collected under `--json` only, like `findings`.
    pub(super) total_unmeasured: usize,
    pub(super) unmeasured: Vec<serde_json::Value>,
    pub(super) censuses: Vec<serde_json::Value>,
    /// forjar#613: how many of `total_drift` are version-pin findings. They
    /// are reported like any drift and never remediated: re-applying a pin
    /// that is behind the live binary is the downgrade itself.
    pub(super) version_drift: usize,
    /// forjar#585: the resolved absolute lock files this verdict was read from.
    /// Empty when no lock was found (the verdict then names the state dir).
    pub(super) lock_files: Vec<String>,
}

impl DriftScan {
    /// Fold one machine's scan into the run's.
    fn absorb(&mut self, mut part: DriftScan) {
        self.total_drift += part.total_drift;
        self.total_unmeasured += part.total_unmeasured;
        self.version_drift += part.version_drift;
        self.lock_files.append(&mut part.lock_files);
        self.findings.append(&mut part.findings);
        self.unmeasured.append(&mut part.unmeasured);
        self.censuses.append(&mut part.censuses);
    }
}

/// Sequential scan fallback for 0-1 machines.
fn scan_sequential(
    state_dir: &Path,
    machine_locks: &[(String, types::StateLock)],
    config: Option<&types::ForjarConfig>,
    scan_opts: ScanOptions,
) -> Result<DriftScan, String> {
    let mut scan = DriftScan {
        machines_checked: machine_locks.len() as u32,
        ..Default::default()
    };
    for (name, lock) in machine_locks {
        check_machine_drift(state_dir, name, lock, config, &mut scan, scan_opts);
    }
    Ok(scan)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_drift(
    config_path: Option<&Path>,
    state_dir: &Path,
    machine_filter: Option<&str>,
    // PMAT-562 (forjar#562, paiml/infra#605): accepted and ignored. The verdict
    // reaches the exit code on EVERY run now; `--tripwire` stays parseable so
    // no cron line on the fleet breaks, and it changes nothing.
    // PMAT-562 (forjar#562, paiml/infra#605): accepted and ignored. The verdict
    // reaches the exit code on EVERY run now; `--tripwire` stays parseable so
    // no cron line on the fleet breaks, and it changes nothing.
    _tripwire_compat: bool,
    alert_cmd: Option<&str>,
    auto_remediate: bool,
    dry_run: bool,
    json: bool,
    verbose: bool,
    env_file: Option<&Path>,
    all_stacks: bool,
    no_task_checks: bool,
) -> Result<(), String> {
    cmd_drift_offline(
        config_path,
        state_dir,
        machine_filter,
        _tripwire_compat,
        alert_cmd,
        auto_remediate,
        dry_run,
        json,
        verbose,
        env_file,
        all_stacks,
        no_task_checks,
        false,
    )
}

fn collect_inode_and_check_scope(
    config: Option<&types::ForjarConfig>,
    machine_filter: Option<&str>,
    all_stacks: bool,
    scan: &DriftScan,
    json: bool,
) -> Result<(usize, usize), String> {
    // forjar#847: inode pressure is drift too (the host, not a resource).
    // forjar#847: inode pressure is drift too (the host, not a resource).
    let counts = match config {
        Some(cfg) => super::inode_gate::machines_drift_count(cfg, machine_filter, json)?,
        None => (0, 0),
    };
    // PMAT-564: a run that inspected NONE of what it was asked about declines
    // before any verdict is drawn from it.
    if let Some(cfg) = config.filter(|_| !all_stacks) {
        super::drift_decline::decline_on_empty_scope(cfg, scan)?;
    }
    Ok(counts)
}

/// `cmd_drift`, plus forjar#613's `--offline`: skip comparing version pins with
/// the latest upstream release. The census names every pin it did not compare.
#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_drift_offline(
    config_path: Option<&Path>,
    state_dir: &Path,
    machine_filter: Option<&str>,
    // PMAT-562 (forjar#562, paiml/infra#605): accepted and ignored. The verdict
    // reaches the exit code on EVERY run now; `--tripwire` stays parseable so
    // no cron line on the fleet breaks, and it changes nothing.
    _tripwire_compat: bool,
    alert_cmd: Option<&str>,
    auto_remediate: bool,
    dry_run: bool,
    json: bool,
    verbose: bool,
    env_file: Option<&Path>,
    all_stacks: bool,
    no_task_checks: bool,
    offline: bool,
) -> Result<(), String> {
    let config = load_drift_config(config_path, env_file)?;
    let scope = drift_scope(config.as_ref(), all_stacks);
    let scope_ref = scope.as_deref();
    if dry_run {
        return cmd_drift_dry_run(
            config.as_ref(),
            state_dir,
            machine_filter,
            scope_ref,
            json,
            no_task_checks,
        );
    }

    ensure_drift_containers(config.as_ref())?;
    let scan_opts = ScanOptions {
        json,
        verbose,
        detect: drift::DriftOptions {
            run_task_checks: !no_task_checks,
            check_upstream: !offline,
            ..drift::DriftOptions::default()
        },
    };
    let scan = scan_machines_for_drift(
        state_dir,
        machine_filter,
        config.as_ref(),
        scope_ref,
        scan_opts,
    )?;
    print_drift_summary(&scan, json)?;
    let (inode_drift, inode_unmeasured) =
        collect_inode_and_check_scope(config.as_ref(), machine_filter, all_stacks, &scan, json)?;
    let total_drift = scan.total_drift + inode_drift;
    let total_unmeasured = scan.total_unmeasured + inode_unmeasured;

    if total_drift > 0 {
        DriftFollowUp {
            config_path,
            state_dir,
            machine_filter,
            alert_cmd,
            auto_remediate,
            json,
            verbose,
        }
        .run(config.as_ref(), total_drift, scan.version_drift)?;
    }

    drift_verdict(total_drift, total_unmeasured).map_err(ForjarError::into_untyped)
}

/// forjar#488: WHAT THIS RUN IS ABOUT.
///
/// `Some(names)` is "the machines this config declares" and is the default
/// whenever a config was loaded. `None` is the whole state dir, which is now
/// reached only by asking for it (`--all-stacks`) or by having no config to
/// scope with — never by pointing `-f` at one machine and being answered
/// about thirty others.
fn drift_scope(config: Option<&types::ForjarConfig>, all_stacks: bool) -> Option<Vec<String>> {
    match (config, all_stacks) {
        (Some(cfg), false) => Some(cfg.machines.keys().cloned().collect()),
        _ => None,
    }
}

/// Container-transport machines are started before anything is scanned.
fn ensure_drift_containers(config: Option<&types::ForjarConfig>) -> Result<(), String> {
    if let Some(cfg) = config {
        for (_, machine) in &cfg.machines {
            if machine.is_container_transport() {
                crate::transport::container::ensure_container(machine)?;
            }
        }
    }
    Ok(())
}

/// forjar#585: the absolute path of the lock a verdict was drawn from.
///
/// A verdict that does not name its lock is unfalsifiable when a tree holds
/// more than one lock for a machine: three callers passing three `--state-dir`s
/// got 2, 3 and 9 DRIFTED from "the same" command and could not tell why.
pub(super) fn resolved_lock_path(state_dir: &Path, machine: &str) -> std::path::PathBuf {
    let p = crate::core::state::lock_file_path(state_dir, machine);
    std::fs::canonicalize(&p)
        .or_else(|_| std::env::current_dir().map(|d| d.join(&p)))
        .unwrap_or(p)
}
