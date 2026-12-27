//! FJ-LOCK-001 C4/C5 (#924, #925): which locks an apply takes, and how long it
//! waits for them.
//!
//! The state `forjar apply` protects is already per machine
//! (`<sd>/<machine>/state.lock.yaml`, `events.jsonl`, `last-apply.yaml`), so
//! the lock is too: `<sd>/<machine>/.forjar.lock`. An apply takes the locks of
//! the machines it will write, in sorted order, so two multi-machine applies
//! cannot deadlock and a hung apply on one machine never blocks another.
//!
//! Files genuinely shared across machines (`forjar.lock.yaml`, generations,
//! outputs) are written under a short [`hold_global_lock`] instead.

use super::lock_info::read_lock_info;
use super::process_lock::{
    force_unlock_path, held_here, hold_paths, live_holder, process_lock_path, ProcessLockGuard,
};
use crate::core::error::ForjarError;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// `--lock-timeout` in milliseconds; 0 (the default) fails fast.
static LOCK_TIMEOUT_MS: AtomicU64 = AtomicU64::new(0);

/// How long a global-lock critical section may be waited on. Those sections
/// are file writes measured in milliseconds, so a minute is a hung holder.
const GLOBAL_LOCK_WAIT: Duration = Duration::from_secs(60);

/// Set the wait applied to every machine lock taken from now on.
pub fn set_lock_timeout(timeout: Duration) {
    let ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
    LOCK_TIMEOUT_MS.store(ms, Ordering::Relaxed);
}

/// The wait set by [`set_lock_timeout`].
pub fn lock_timeout() -> Duration {
    Duration::from_millis(LOCK_TIMEOUT_MS.load(Ordering::Relaxed))
}

/// Parse a `--lock-timeout` value: `0`, `5s`, `250ms`, `2m`, `1h`; a bare
/// number is seconds.
pub fn parse_lock_timeout(s: &str) -> Result<Duration, String> {
    let s = s.trim();
    let split = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let n: u64 = num
        .parse()
        .map_err(|_| format!("invalid --lock-timeout '{s}' (examples: 0, 5s, 250ms, 2m)"))?;
    let ms = match unit {
        "" | "s" => n.checked_mul(1000),
        "ms" => Some(n),
        "m" => n.checked_mul(60_000),
        "h" => n.checked_mul(3_600_000),
        _ => None,
    };
    ms.map(Duration::from_millis)
        .ok_or_else(|| format!("invalid --lock-timeout '{s}' (examples: 0, 5s, 250ms, 2m)"))
}

/// `<sd>/<machine>/.forjar.lock`. A machine name is a directory name; one that
/// could leave the state dir is refused.
pub fn machine_lock_path(state_dir: &Path, machine: &str) -> Result<PathBuf, String> {
    if machine.is_empty() || machine == "." || machine == ".." || machine.contains(['/', '\\']) {
        return Err(format!(
            "machine name '{machine}' is not a valid lock scope"
        ));
    }
    Ok(state_dir.join(machine).join(".forjar.lock"))
}

/// `<sd>/.forjar.global.lock`, the short lock over files shared by machines.
pub fn global_guard_path(state_dir: &Path) -> PathBuf {
    state_dir.join(".forjar.global.lock")
}

/// Take the lock of every machine in `machines`, sorted and de-duplicated,
/// waiting up to the configured `--lock-timeout` for each holder. With
/// `force_unlock`, a dead holder is cleared first and a live one is refused.
pub fn hold_machine_locks(
    state_dir: &Path,
    machines: &[String],
    force_unlock: bool,
) -> Result<ProcessLockGuard, String> {
    let mut names: Vec<&String> = machines.iter().collect();
    names.sort();
    names.dedup();
    let mut paths = Vec::with_capacity(names.len());
    for m in names {
        paths.push(machine_lock_path(state_dir, m)?);
    }
    hold_beside_no_restore(state_dir, &paths, force_unlock, lock_timeout())
}

/// Take the short global lock for a write to a file shared by machines.
/// Re-entrant on the same thread, so nested writers join the hold.
pub fn hold_global_lock(state_dir: &Path) -> Result<ProcessLockGuard, String> {
    std::fs::create_dir_all(state_dir).map_err(|e| format!("cannot create state dir: {e}"))?;
    hold_paths(&[global_guard_path(state_dir)], false, GLOBAL_LOCK_WAIT)
}

/// Takes `paths` while nobody holds the whole state ([`hold_every_machine`]).
///
/// That command takes the root lock and then looks for machine locks; this
/// takes the machine locks and then looks for the root lock. So one of the two
/// sees the other, also for a machine that had no state yet (#920). The one
/// here steps back: it gives up what it took, and tries again until `wait` ends.
fn hold_beside_no_restore(
    state_dir: &Path,
    paths: &[PathBuf],
    force_unlock: bool,
    wait: Duration,
) -> Result<ProcessLockGuard, String> {
    let whole = process_lock_path(state_dir);
    let joins = |path: &PathBuf| held_here(|held| held == path);
    if joins(&whole) || (!paths.is_empty() && paths.iter().all(joins)) {
        let _made = Folders::make(paths)?;
        return hold_paths(paths, force_unlock, wait);
    }
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let refusal = match live_holder(&whole) {
            Some(holder) => holder,
            None => match hold_once(&whole, paths, force_unlock, left)? {
                Ok(guard) => return Ok(guard),
                Err(refusal) => refusal,
            },
        };
        if Instant::now() >= deadline {
            return Err(refusal);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// One try. The inner error is a restore that came in between: worth a retry.
fn hold_once(
    whole: &Path,
    paths: &[PathBuf],
    force_unlock: bool,
    wait: Duration,
) -> Result<Result<ProcessLockGuard, String>, String> {
    let _made = Folders::make(paths)?;
    let replaced = "the state was replaced just now, please run again".to_string();
    match hold_paths(paths, force_unlock, wait) {
        Ok(guard) => match live_holder(whole) {
            None if guard.is_intact() => Ok(Ok(guard)),
            holder => Ok(Err(holder.unwrap_or(replaced))),
        },
        // The restore removed the empty folder before the lock was in it.
        Err(_) if paths.iter().any(|p| !p.with_file_name("").exists()) => {
            Ok(Err(live_holder(whole).unwrap_or(replaced)))
        }
        Err(e) => Err(e),
    }
}

/// The machine folders that a try made. Those that hold nothing go again when
/// it ends, so a refused `apply` leaves none behind.
struct Folders(Vec<PathBuf>);

impl Folders {
    fn make(locks: &[PathBuf]) -> Result<Self, String> {
        let mut made = Self(Vec::new());
        for dir in locks.iter().filter_map(|l| l.parent()) {
            if !dir.exists() {
                std::fs::create_dir_all(dir)
                    .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
                made.0.push(dir.to_path_buf());
            }
        }
        Ok(made)
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        for dir in &self.0 {
            let _ = std::fs::remove_dir(dir); // fails when a lock is in it
        }
    }
}

/// #920: the hold of a command that works on the WHOLE state dir (`undo`,
/// `rollback --generation`, `snapshot restore`): the root lock, which keeps
/// every machine lock from being taken, and then each machine lock there is.
pub fn hold_every_machine(state_dir: &Path) -> Result<ProcessLockGuard, ForjarError> {
    hold_every_machine_within(state_dir, lock_timeout())
}

fn hold_every_machine_within(
    state_dir: &Path,
    wait: Duration,
) -> Result<ProcessLockGuard, ForjarError> {
    let root = [process_lock_path(state_dir)];
    // The root lock keeps every other forjar from working on a machine. One that
    // steps back right now holds a lock for a moment, and is no reason to stop.
    if held_here(|p| p == root[0]) {
        return hold_paths(&root, false, Duration::ZERO).map_err(ForjarError::other);
    }
    // Who holds one of the locks already (`apply --rollback-on-failure`) must
    // not wait for the others: their holders may wait for that one.
    let nested = held_here(|p| p.starts_with(state_dir));
    let deadline = Instant::now() + if nested { Duration::ZERO } else { wait };
    let left = || deadline.saturating_duration_since(Instant::now());
    let mut guard = hold_paths(&root, false, left()).map_err(ForjarError::other)?;
    let paths = machine_locks_in(state_dir)
        .map_err(|e| ForjarError::other(format!("cannot read {}: {e}", state_dir.display())))?;
    guard.join(hold_paths(&paths, false, left()).map_err(ForjarError::other)?);
    Ok(guard)
}

/// The lock of every machine that has state, encrypted or not, or a lock.
fn machine_locks_in(state_dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(state_dir)? {
        let dir = entry?.path();
        let has = |file: &str| dir.join(file).exists();
        if has(".forjar.lock") || has("state.lock.yaml") || has("state.lock.yaml.age") {
            paths.push(dir.join(".forjar.lock"));
        }
    }
    paths.sort();
    Ok(paths)
}

/// Is `name` a lock, its queue or its staging file? These say who works on the
/// state now. They are no part of it: never copied into a generation or a
/// snapshot, never removed by a restore.
pub fn is_lock_file(name: &str) -> bool {
    name.starts_with(".forjar.lock") || name.starts_with(".forjar.global.lock")
}

/// Every lock file under a state dir: the root lock, the global lock and one
/// per machine directory.
fn all_lock_paths(state_dir: &Path) -> Vec<PathBuf> {
    let mut paths = vec![state_dir.join(".forjar.lock"), global_guard_path(state_dir)];
    if let Ok(entries) = std::fs::read_dir(state_dir) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                paths.push(e.path().join(".forjar.lock"));
            }
        }
    }
    paths.sort();
    paths
}

/// `forjar apply --force-unlock <ID>`: remove the lock carrying `id`, unless
/// its holder is alive on this host. Names no existing lock: an error, so a
/// typo is never mistaken for a cleared lock.
pub fn force_unlock_by_id(state_dir: &Path, id: &str) -> Result<PathBuf, String> {
    let found = all_lock_paths(state_dir)
        .into_iter()
        .find(|p| read_lock_info(p).is_some_and(|i| i.id == id));
    let Some(path) = found else {
        return Err(format!(
            "--force-unlock {id}: no lock under {} carries that id",
            state_dir.display()
        ));
    };
    force_unlock_path(&path, Some(id))?;
    Ok(path)
}

#[cfg(test)]
mod tests;
