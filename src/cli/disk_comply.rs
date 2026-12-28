//! `forjar disk comply`: is there room on this computer, and is it kept (#1556).
//!
//! The `disk_budget` resources of the config say what is asked. The command
//! judges the computer it runs on and changes nothing.

use super::commands::{DiskCmd, DiskComplyArgs};
use super::comply::{config_of, on_this_computer, report, Judged};
use crate::core::error::ForjarError;
use crate::core::types::{ReclaimKind, Resource, ResourceType};
use crate::resources::disk_budget::budget_of;
use std::path::{Path, PathBuf};

const GIB: u64 = 1 << 30;

/// Directories that programs fill without asking, apart from `TMPDIR`.
const SCRATCH: &[&str] = &["/tmp", "/var/tmp"];

pub(crate) fn dispatch_disk(cmd: &DiskCmd) -> Result<(), ForjarError> {
    let DiskCmd::Comply(args) = cmd;
    disk_comply(args)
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
        Err(e) => return Judged::unknown(rule, e),
    };
    let path = budget.path.as_deref().unwrap_or("/");
    match free_bytes(Path::new(path)) {
        Err(e) => Judged::unknown(rule, e.into_message()),
        Ok(free) => Judged::found(rule, below_floor(path, free, floor)),
    }
}

/// The finding when `free` bytes are less than `floor` GiB.
fn below_floor(path: &str, free: u64, floor: u64) -> Vec<String> {
    if free >= floor.saturating_mul(GIB) {
        return Vec::new();
    }
    let free = free / GIB;
    vec![format!("{path}: {free} GiB free, the floor is {floor} GiB")]
}

fn tmpdir(value: Option<&Path>) -> Judged {
    let fault = match value {
        None => Some("TMPDIR is not set, so programs fill /tmp".to_string()),
        Some(p) if !p.is_absolute() || !p.is_dir() => {
            Some(format!("TMPDIR is not a directory: {}", p.display()))
        }
        Some(_) => None,
    };
    Judged::found("tmpdir", fault.into_iter().collect())
}

/// Does a rule clean everything old under `dir`? Only `ttl_tree` does: the other
/// kinds each remove one sort of directory and leave the rest. `dir` is the real
/// path, without links and `..`; a root is compared by its real path as well.
fn cleaned(dir: &Path, budgets: &[Resource]) -> bool {
    let rules = budgets.iter().flat_map(|b| &b.budget.reclaim);
    let mut roots = rules
        .filter(|r| r.kind == ReclaimKind::TtlTree)
        .flat_map(|r| &r.roots);
    let whole_names = glob::MatchOptions {
        require_literal_separator: true,
        ..Default::default()
    };
    roots.any(|root| {
        let real = Path::new(root).canonicalize();
        let pattern = glob::Pattern::new(root.trim_end_matches('/'));
        dir.ancestors().any(|d| {
            let named = |p: &glob::Pattern| p.matches_path_with(d, whole_names);
            real.as_ref().is_ok_and(|r| r == d) || pattern.as_ref().is_ok_and(named)
        })
    })
}

fn scratch_cleanup(tmp: Option<&Path>, budgets: &[Resource]) -> Judged {
    let dirs = SCRATCH.iter().map(PathBuf::from);
    let dirs = dirs.chain(tmp.map(Path::to_path_buf));
    let real: std::collections::BTreeSet<_> = dirs.filter_map(|d| d.canonicalize().ok()).collect();
    let bare = real.iter().filter(|d| d.is_dir() && !cleaned(d, budgets));
    let why = |d: &PathBuf| format!("{}: no ttl_tree rule cleans it", d.display());
    Judged::found("scratch-cleanup", bare.map(why).collect())
}

fn disk_comply(args: &DiskComplyArgs) -> Result<(), ForjarError> {
    let config = config_of(&args.file)?;
    let budget = |r: &Resource| r.resource_type == ResourceType::DiskBudget;
    let tmp = std::env::var_os("TMPDIR").map(PathBuf::from);
    let mut rows = vec![tmpdir(tmp.as_deref())];
    match on_this_computer(&config, args.machine.as_deref(), budget) {
        Err(no) => rows.push(no),
        Ok(mine) if mine.is_empty() => {
            let why = "no disk_budget asks anything of this computer".to_string();
            rows.push(Judged::unknown("free-space", why.clone()));
            rows.push(Judged::unknown("scratch-cleanup", why));
        }
        Ok(mine) => {
            let budgets: Vec<Resource> = mine.into_iter().map(|(_, r)| r).collect();
            rows.extend(budgets.iter().map(free_space));
            rows.push(scratch_cleanup(tmp.as_deref(), &budgets));
        }
    }
    report(&args.file, args.format, &rows, &[])
}
