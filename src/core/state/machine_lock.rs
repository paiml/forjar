//! PMAT-919 (forjar#919): per-machine state locks.
//!
//! The old lock was ONE file (`.forjar.lock`) over the whole state dir, so a
//! hung `forjar apply` against `intel` blocked every apply to `lambda` too
//! (measured 2026-11-09: 117 resources failed behind PID 1700316). Applies now
//! lock only the machines they converge: `.forjar.lock.<machine>`. Locks are
//! taken in sorted order (no deadlock) and rolled back on partial failure.
//! Staleness reaping reuses the TOCTOU-guarded logic of `process_lock`.

use super::process_lock::{parse_lock_pid, reap_or_reject_stale_lock, ReapOutcome};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PREFIX: &str = ".forjar.lock.";
const POLL: Duration = Duration::from_millis(100);

/// Lock file for one machine. The name is sanitised so a machine key can
/// never address a path outside the state dir.
pub fn machine_lock_path(state_dir: &Path, machine: &str) -> PathBuf {
    let safe: String = machine
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    state_dir.join(format!("{PREFIX}{}", safe.replace("..", "__")))
}

/// Parse `FORJAR_LOCK_WAIT_SECS` (None / junk => fail fast, the old behaviour).
pub fn lock_wait_from(raw: Option<&str>) -> Duration {
    raw.and_then(|s| s.trim().parse::<u64>().ok())
        .map_or(Duration::ZERO, Duration::from_secs)
}

/// The wait configured in the environment.
pub fn lock_wait_from_env() -> Duration {
    lock_wait_from(std::env::var("FORJAR_LOCK_WAIT_SECS").ok().as_deref())
}

fn content(machine: &str) -> String {
    format!(
        "pid: {}\nmachine: {}\nstarted_at: {}\n",
        std::process::id(),
        machine,
        crate::tripwire::eventlog::now_iso8601()
    )
}

fn age_secs(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map_or(0, |d| d.as_secs())
}

fn held_msg(path: &Path, machine: &str, pid: u32) -> String {
    format!(
        "machine '{machine}' is locked by PID {pid} (held for {}s, {}). \
         Other machines are unaffected. If this is stale, run: forjar apply --force-unlock",
        age_secs(path),
        path.display()
    )
}

fn try_one(state_dir: &Path, machine: &str) -> Result<(), String> {
    use std::io::Write;
    let path = machine_lock_path(state_dir, machine);
    for _ in 0..5 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                return f
                    .write_all(content(machine).as_bytes())
                    .map_err(|e| format!("cannot write lock file: {e}"));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if let ReapOutcome::HeldByLivePid(_) = reap_or_reject_stale_lock(&path)? {
                    let pid = std::fs::read_to_string(&path)
                        .ok()
                        .and_then(|c| parse_lock_pid(&c))
                        .unwrap_or(0);
                    return Err(held_msg(&path, machine, pid));
                }
            }
            Err(e) => return Err(format!("cannot create lock file: {e}")),
        }
    }
    Err(format!("could not acquire lock for machine '{machine}'"))
}

/// Acquire locks for `machines` (sorted, de-duplicated), waiting up to `wait`
/// for a live holder. All-or-nothing: on failure nothing stays locked.
pub fn acquire_machine_locks(
    state_dir: &Path,
    machines: &[String],
    wait: Duration,
) -> Result<(), String> {
    std::fs::create_dir_all(state_dir).map_err(|e| format!("cannot create state dir: {e}"))?;
    let mut sorted: Vec<String> = machines.to_vec();
    sorted.sort();
    sorted.dedup();
    let deadline = Instant::now() + wait;
    let mut held: Vec<String> = Vec::new();
    for m in &sorted {
        loop {
            match try_one(state_dir, m) {
                Ok(()) => {
                    held.push(m.clone());
                    break;
                }
                Err(e) if e.contains("is locked by PID") && Instant::now() < deadline => {
                    std::thread::sleep(POLL);
                }
                Err(e) => {
                    release_machine_locks(state_dir, &held);
                    return Err(e);
                }
            }
        }
    }
    Ok(())
}

/// Release the locks for `machines`.
pub fn release_machine_locks(state_dir: &Path, machines: &[String]) {
    for m in machines {
        let _ = std::fs::remove_file(machine_lock_path(state_dir, m));
    }
}

fn live_other(path: &Path, machine: &str) -> Option<String> {
    let c = std::fs::read_to_string(path).ok()?;
    let pid = parse_lock_pid(&c)?;
    (pid != std::process::id() && Path::new(&format!("/proc/{pid}")).exists())
        .then(|| held_msg(path, machine, pid))
}

/// READ-ONLY probe for the preflight: is any of `machines` held by another live PID?
pub fn locked_machines_by_other_live_pid(state_dir: &Path, machines: &[String]) -> Option<String> {
    machines
        .iter()
        .find_map(|m| live_other(&machine_lock_path(state_dir, m), m))
}

/// READ-ONLY probe over every machine lock (used where no machine set is known).
pub fn any_machine_lock_held_by_other_live_pid(state_dir: &Path) -> Option<String> {
    let rd = std::fs::read_dir(state_dir).ok()?;
    rd.flatten().find_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        let m = name.strip_prefix(PREFIX)?.to_string();
        live_other(&e.path(), &m)
    })
}

/// `--force-unlock`: remove every machine lock.
pub fn force_unlock_machine_locks(state_dir: &Path) -> Result<(), String> {
    let Ok(rd) = std::fs::read_dir(state_dir) else {
        return Ok(());
    };
    for e in rd.flatten() {
        if e.file_name().to_string_lossy().starts_with(PREFIX) {
            std::fs::remove_file(e.path()).map_err(|e| format!("cannot remove lock file: {e}"))?;
        }
    }
    Ok(())
}

/// Executor entry: honour `--force-unlock`, then lock `machines` (waiting up to
/// `FORJAR_LOCK_WAIT_SECS`, default fail-fast).
pub fn lock_for_apply(state_dir: &Path, machines: &[String], force: bool) -> Result<(), String> {
    if force {
        super::process_lock::force_unlock(state_dir)?;
        force_unlock_machine_locks(state_dir)?;
    }
    acquire_machine_locks(state_dir, machines, lock_wait_from_env())
}
