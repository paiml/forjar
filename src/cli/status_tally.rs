//! How many resources are in each state (PMAT-2526).

use super::helpers::read_lock;
use crate::core::types::{ResourceLock, ResourceStatus, StateLock};
use std::path::Path;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct StatusTally {
    pub total: usize,
    pub converged: usize,
    pub failed: usize,
    pub drifted: usize,
    pub unknown: usize,
}

impl StatusTally {
    pub fn of<'a>(resources: impl IntoIterator<Item = &'a ResourceLock>) -> Self {
        let mut tally = Self::default();
        for resource in resources {
            tally.total += 1;
            match resource.status {
                ResourceStatus::Converged => tally.converged += 1,
                ResourceStatus::Failed => tally.failed += 1,
                ResourceStatus::Drifted => tally.drifted += 1,
                ResourceStatus::Unknown => tally.unknown += 1,
            }
        }
        tally
    }

    pub fn in_words(&self) -> String {
        let Self {
            converged,
            failed,
            drifted,
            ..
        } = self;
        format!("{converged} converged, {failed} failed, {drifted} drifted")
    }

    pub fn of_locks<'a>(locks: impl IntoIterator<Item = &'a StateLock>) -> Self {
        Self::of(locks.into_iter().flat_map(|l| l.resources.values()))
    }

    /// Over the locks of `machines`; one that is missing or can not be read does not count.
    pub fn of_machines(state_dir: &Path, machines: &[String]) -> Self {
        let locks: Vec<_> = machines
            .iter()
            .filter_map(|m| read_lock(state_dir, m))
            .collect();
        Self::of_locks(&locks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_state_is_counted_and_a_broken_lock_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let resource =
            |id: &str, status: &str| format!("  {id}: {{type: file, status: {status}, hash: h}}\n");
        let lock = format!(
            "schema: '1.0'\nmachine: a\nhostname: a\ngenerated_at: t\ngenerator: g\nblake3_version: '1'\nresources:\n{}{}{}{}{}",
            resource("r1", "converged"),
            resource("r2", "converged"),
            resource("r3", "failed"),
            resource("r4", "drifted"),
            resource("r5", "unknown"),
        );
        for (machine, text) in [("a", lock.as_str()), ("b", "not: [a lock"), ("c", &lock)] {
            std::fs::create_dir(dir.path().join(machine)).unwrap();
            std::fs::write(dir.path().join(machine).join("state.lock.yaml"), text).unwrap();
        }
        let machines = ["a", "b", "c", "none"].map(String::from);
        let expected = StatusTally {
            total: 10,
            converged: 4,
            failed: 2,
            drifted: 2,
            unknown: 2,
        };
        assert_eq!(StatusTally::of_machines(dir.path(), &machines), expected);
    }
}
