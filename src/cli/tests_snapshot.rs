//! Tests: Snapshot management.

#![allow(unused_imports)]
use super::helpers::*;
use super::helpers_state::*;
use super::helpers_time::*;
use super::snapshot::*;
use crate::core::types::ProvenanceEvent;
use crate::core::{codegen, executor, migrate, parser, planner, resolver, secrets, state, types};
use crate::transport;
use crate::tripwire::{anomaly, drift, eventlog, tracer};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fj260_snapshot_save_and_list() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();
        // Create some state data
        let machine_dir = state_dir.join("m1");
        std::fs::create_dir_all(&machine_dir).unwrap();
        std::fs::write(machine_dir.join("state.lock.yaml"), "schema: '1.0'").unwrap();

        // Save snapshot
        cmd_snapshot_save("before-update", &state_dir).unwrap();

        // Verify snapshot dir exists
        let snap = state_dir.join("snapshots").join("before-update");
        assert!(snap.exists());
        assert!(snap.join(".snapshot.yaml").exists());
        assert!(snap.join("m1").join("state.lock.yaml").exists());

        // List snapshots
        cmd_snapshot_list(&state_dir, false).unwrap();
        cmd_snapshot_list(&state_dir, true).unwrap();
    }

    #[test]
    fn test_fj260_snapshot_save_duplicate_fails() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();

        cmd_snapshot_save("v1", &state_dir).unwrap();
        let result = cmd_snapshot_save("v1", &state_dir);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("already exists"));
    }

    #[test]
    fn test_fj260_snapshot_restore() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();
        let machine_dir = state_dir.join("m1");
        std::fs::create_dir_all(&machine_dir).unwrap();
        std::fs::write(machine_dir.join("state.lock.yaml"), "version: 1").unwrap();

        // Save snapshot
        cmd_snapshot_save("checkpoint", &state_dir).unwrap();

        // Modify state
        std::fs::write(machine_dir.join("state.lock.yaml"), "version: 2").unwrap();
        assert_eq!(
            std::fs::read_to_string(machine_dir.join("state.lock.yaml")).unwrap(),
            "version: 2"
        );

        // Restore (without --yes should fail)
        let result = cmd_snapshot_restore("checkpoint", &state_dir, false);
        assert!(result.is_err());

        // Restore with --yes
        cmd_snapshot_restore("checkpoint", &state_dir, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(machine_dir.join("state.lock.yaml")).unwrap(),
            "version: 1"
        );
    }

    #[test]
    fn test_fj260_snapshot_delete() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();

        cmd_snapshot_save("temp", &state_dir).unwrap();
        assert!(state_dir.join("snapshots").join("temp").exists());

        cmd_snapshot_delete("temp", &state_dir).unwrap();
        assert!(!state_dir.join("snapshots").join("temp").exists());
    }

    #[test]
    fn test_fj260_snapshot_delete_nonexistent() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();

        let result = cmd_snapshot_delete("ghost", &state_dir);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("does not exist"));
    }

    #[test]
    fn test_fj260_snapshot_restore_nonexistent() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();

        let result = cmd_snapshot_restore("ghost", &state_dir, true);
        assert!(result.is_err());
    }

    #[test]
    fn test_fj260_snapshot_list_empty() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        std::fs::create_dir_all(&state_dir).unwrap();

        // No snapshots dir yet
        cmd_snapshot_list(&state_dir, false).unwrap();
        cmd_snapshot_list(&state_dir, true).unwrap();
    }

    #[test]
    fn test_fj260_snapshot_preserves_multiple_machines() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state");
        for m in &["web", "db", "cache"] {
            let md = state_dir.join(m);
            std::fs::create_dir_all(&md).unwrap();
            std::fs::write(md.join("state.lock.yaml"), format!("machine: {m}")).unwrap();
        }

        cmd_snapshot_save("multi", &state_dir).unwrap();

        let snap = state_dir.join("snapshots").join("multi");
        for m in &["web", "db", "cache"] {
            assert!(snap.join(m).join("state.lock.yaml").exists());
        }
    }

    #[test]
    fn test_fj260_snapshot_save_no_state_dir() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("nonexistent");
        let result = cmd_snapshot_save("test", &state_dir);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("does not exist"));
    }

    #[test]
    fn test_fj260_copy_dir_recursive() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("a.txt"), "aaa").unwrap();
        std::fs::write(src.join("sub").join("b.txt"), "bbb").unwrap();
        std::fs::write(src.join("skip.me"), "skip").unwrap();

        std::fs::create_dir_all(&dst).unwrap();
        copy_dir_recursive(&src, &dst, "skip.me").unwrap();

        assert!(dst.join("a.txt").exists());
        assert!(dst.join("sub").join("b.txt").exists());
        assert!(!dst.join("skip.me").exists());
    }

    // ── FJ-262: Apply report with per-resource timing ──
}

/// `snapshot restore` replaces the files shared by machines, so it waits for
/// who writes them now.
#[test]
fn falsify_920_a_snapshot_restore_waits_for_the_global_lock() {
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    std::fs::create_dir_all(sd.join("snapshots/s")).unwrap();
    std::fs::write(sd.join("forjar.lock.yaml"), "x").unwrap();
    let global = crate::core::state::hold_global_lock(sd).unwrap();
    std::thread::scope(|s| {
        let restore = s.spawn(|| cmd_snapshot_restore("s", sd, true));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(sd.join("forjar.lock.yaml").exists(), "it did not wait");
        drop(global);
        restore.join().unwrap().unwrap();
    });
    assert!(!sd.join("forjar.lock.yaml").exists());
}

/// From the review of #2493: restores and applies of a new machine at the same
/// time. No two hold the state at once, each is refused only because of the
/// other, never for a folder that went away, and a restore ends well.
#[test]
fn falsify_920_restores_and_a_new_machine_do_not_break_each_other() {
    use crate::core::state::hold_every_machine;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    let (done, restoring) = (AtomicBool::new(false), AtomicBool::new(false));
    let applies = |machines: &[&str]| applies_until(sd, machines, &done, &restoring);
    std::thread::scope(|s| {
        let one = s.spawn(|| applies(&["a"]));
        let two = s.spawn(|| applies(&["a", "b"]));
        let (mut cleared, mut faults) = (0, Vec::new());
        for _ in 0..3000 {
            match hold_every_machine(sd) {
                Ok(_whole) => {
                    restoring.store(true, SeqCst);
                    let end = clear_state_dir(sd, &[]);
                    faults.extend(end.err().map(|e| e.into_message()));
                    cleared += 1;
                    restoring.store(false, SeqCst);
                }
                Err(e) => faults.extend(fault_920(e.into_message())),
            }
        }
        done.store(true, SeqCst);
        for (held, others) in [one.join().unwrap(), two.join().unwrap()] {
            assert!(held > 0, "no apply got its locks");
            faults.extend(others);
        }
        assert!(cleared > 0, "no restore got the locks");
        assert!(faults.is_empty(), "{} faults: {faults:?}", faults.len());
    });
}

/// What went wrong, unless it is that another one holds the lock.
fn fault_920(e: String) -> Option<String> {
    (!e.contains("locked by PID")).then_some(e)
}

/// Take the locks of `machines` again and again until `done`: how often that
/// worked, and what went wrong.
fn applies_until(
    sd: &std::path::Path,
    machines: &[&str],
    done: &std::sync::atomic::AtomicBool,
    restoring: &std::sync::atomic::AtomicBool,
) -> (usize, Vec<String>) {
    use std::sync::atomic::Ordering::SeqCst;
    let machines: Vec<String> = machines.iter().map(|m| m.to_string()).collect();
    let (mut held, mut faults) = (0, Vec::new());
    while !done.load(SeqCst) {
        match crate::core::state::hold_machine_locks(sd, &machines, false) {
            Ok(_guard) if restoring.load(SeqCst) => faults.push("beside".to_string()),
            Ok(_guard) => held += 1,
            Err(e) => faults.extend(fault_920(e)),
        }
    }
    (held, faults)
}

/// #920: a restore removed the lock of a running `apply`, and a snapshot or a
/// generation took a copy of it along.
#[test]
fn falsify_920_a_restore_keeps_the_locks_and_no_copy_has_one() {
    use super::generation::{create_generation, rollback_to_generation};
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    let write = |name: &str, text: &str| {
        let path = sd.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let locks = [".forjar.lock", "m/.forjar.lock"];
    write("m/state.lock.yaml", "old");
    let _root = crate::core::state::hold_process_lock(sd, false).unwrap();
    let _m = crate::core::state::hold_machine_locks(sd, &["m".to_string()], false).unwrap();
    let read = |l: &str| std::fs::read_to_string(sd.join(l)).unwrap();
    let held = locks.map(read);
    cmd_snapshot_save("one", sd).unwrap();
    create_generation(sd, None).unwrap();
    for copy in ["snapshots/one", "generations/0"] {
        assert!(sd.join(copy).join("m/state.lock.yaml").exists(), "{copy}");
        let taken = locks.iter().any(|l| sd.join(copy).join(l).exists());
        assert!(!taken, "{copy} holds a lock");
    }
    let restores: [&dyn Fn() -> Result<(), String>; 2] = [
        &|| rollback_to_generation(sd, 0, true),
        &|| cmd_snapshot_restore("one", sd, true),
    ];
    for restore in restores {
        write("m/state.lock.yaml", "new");
        write("later/state.lock.yaml", "new");
        restore().unwrap();
        assert_eq!(locks.map(read), held, "a lock went away or changed");
        assert_eq!(read("m/state.lock.yaml"), "old");
        assert!(!sd.join("later").exists(), "a machine of today is left");
    }
}
