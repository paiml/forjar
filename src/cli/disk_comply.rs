//! `forjar disk comply`: is there room on this computer, and is it kept (#1556).
//!
//! The `disk_budget` resources of the config say what is asked. The command
//! judges the computer it runs on and changes nothing.

use super::commands::{DiskCmd, DiskComplyArgs};
use super::comply::{config_of, report, Judged};
use crate::core::error::ForjarError;
use crate::core::types::{ForjarConfig, ReclaimKind, Resource, ResourceType};
use crate::core::verdict::Verdict;
use crate::resources::disk_budget::budget_of;
use std::path::{Path, PathBuf};

const GIB: u64 = 1 << 30;

/// Directories that programs fill without asking, apart from `TMPDIR`.
const SCRATCH: &[&str] = &["/tmp", "/var/tmp"];

pub(crate) fn dispatch_disk(cmd: &DiskCmd) -> Result<(), ForjarError> {
    let DiskCmd::Comply(args) = cmd;
    disk_comply(args)
}

/// The budgets of this computer. The config does not say which of its machines
/// that is, so with budgets on several of them it has to be named.
fn budgets<'a>(
    config: &'a ForjarConfig,
    machine: Option<&str>,
) -> Result<Vec<&'a Resource>, ForjarError> {
    let no = |why: String| Err(ForjarError::partial(format!("no verdict: {why}")));
    if let Some(name) = machine.filter(|m| !config.machines.contains_key(*m)) {
        return no(format!("the config has no machine `{name}`"));
    }
    let all = config.resources.values();
    let mine = all.filter(|r| {
        r.resource_type == ResourceType::DiskBudget
            && machine.is_none_or(|m| r.machine.iter().any(|x| x == m))
    });
    let mine: Vec<&Resource> = mine.collect();
    let on: std::collections::BTreeSet<_> = mine.iter().flat_map(|r| r.machine.iter()).collect();
    if machine.is_none() && on.len() > 1 {
        return no("several machines have a disk_budget; name this one with -m".to_string());
    }
    Ok(mine)
}

fn judged(rule: &str, verdict: Verdict, finding: Option<String>) -> Judged {
    Judged {
        rule: rule.to_string(),
        verdict,
        findings: finding.into_iter().collect(),
    }
}

/// Free bytes for an ordinary user on the filesystem of `path`.
fn free_bytes(path: &Path) -> Result<u64, ForjarError> {
    let stat = nix::sys::statvfs::statvfs(path).map_err(|e| {
        ForjarError::partial(format!("{}: free space not measured: {e}", path.display()))
    })?;
    #[allow(clippy::unnecessary_cast)] // the field widths differ on macOS
    let (blocks, size) = (stat.blocks_available() as u64, stat.fragment_size() as u64);
    Ok(blocks.saturating_mul(size))
}

/// The floor is `budget_critical_free_gb`, as for the `disk_budget` check.
fn free_space(budget: &Resource) -> Judged {
    let rule = "free-space";
    let floor = match budget_of(budget) {
        Ok(b) => b.critical_free_gb,
        Err(e) => return judged(rule, Verdict::NoVerdict, Some(e)),
    };
    let path = budget.path.as_deref().unwrap_or("/");
    match free_bytes(Path::new(path)) {
        Err(e) => judged(rule, Verdict::NoVerdict, Some(e.into_message())),
        Ok(free) if free >= floor.saturating_mul(GIB) => judged(rule, Verdict::Pass, None),
        Ok(free) => {
            let short = format!("{path}: {} GiB free, the floor is {floor} GiB", free / GIB);
            judged(rule, Verdict::Fail, Some(short))
        }
    }
}

fn tmpdir(value: Option<&Path>) -> Judged {
    let fault = match value {
        None => Some("TMPDIR is not set, so programs fill /tmp".to_string()),
        Some(p) if !p.is_absolute() || !p.is_dir() => {
            Some(format!("TMPDIR is not a directory: {}", p.display()))
        }
        Some(_) => None,
    };
    let verdict = if fault.is_some() {
        Verdict::Fail
    } else {
        Verdict::Pass
    };
    judged("tmpdir", verdict, fault)
}

/// Does a rule clean everything old under `dir`? Only `ttl_tree` does: the other
/// kinds each remove one sort of directory and leave the rest.
fn cleaned(dir: &Path, budgets: &[&Resource]) -> bool {
    let rules = budgets.iter().flat_map(|b| &b.budget.reclaim);
    let mut roots = rules
        .filter(|r| r.kind == ReclaimKind::TtlTree)
        .flat_map(|r| &r.roots);
    let whole_names = glob::MatchOptions {
        require_literal_separator: true,
        ..Default::default()
    };
    roots.any(|root| {
        let root = glob::Pattern::new(root.trim_end_matches('/'));
        root.is_ok_and(|p| dir.ancestors().any(|d| p.matches_path_with(d, whole_names)))
    })
}

fn scratch_cleanup(scratch: &[PathBuf], budgets: &[&Resource]) -> Judged {
    let bare = scratch.iter().filter(|d| !cleaned(d, budgets));
    let findings: Vec<String> = bare
        .map(|d| format!("{}: no ttl_tree rule cleans it", d.display()))
        .collect();
    let verdict = if findings.is_empty() {
        Verdict::Pass
    } else {
        Verdict::Fail
    };
    Judged {
        rule: "scratch-cleanup".to_string(),
        verdict,
        findings,
    }
}

fn disk_comply(args: &DiskComplyArgs) -> Result<(), ForjarError> {
    let config = config_of(&args.file)?;
    let budgets = budgets(&config, args.machine.as_deref())?;
    let tmp = std::env::var_os("TMPDIR").map(PathBuf::from);
    let mut scratch: Vec<PathBuf> = SCRATCH.iter().map(PathBuf::from).collect();
    scratch.extend(tmp.clone());
    scratch.retain(|d| d.is_dir());
    scratch.sort();
    scratch.dedup();

    let mut rows: Vec<Judged> = budgets.iter().map(|b| free_space(b)).collect();
    if rows.is_empty() {
        let why = "no disk_budget names a floor for this computer".to_string();
        rows.push(judged("free-space", Verdict::NoVerdict, Some(why)));
    }
    rows.push(tmpdir(tmp.as_deref()));
    rows.push(scratch_cleanup(&scratch, &budgets));
    report(&args.file, args.format, &rows, &[])
}
