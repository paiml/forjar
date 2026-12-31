//! Regression tests for #2517: under-lock source re-checks, pre-/post-lock
//! `undo --resume` snapshot verification, snapshot name validation, and
//! preserving `generations/` + `.snapshots/` across snapshot save/restore.

use super::generation::{
    create_generation, current_generation, rollback_to_generation, rollback_to_generation_hook,
};
use super::snapshot::{
    cmd_snapshot_delete, cmd_snapshot_restore, cmd_snapshot_save, snapshot_restore_hook,
};
use super::undo::{cmd_undo_resume, write_undo_progress};
use super::undo_replay::{lock_and_load_resume_snapshot_hook, recheck_resume_target};
use crate::core::types::{ResourceProgress, ResourceProgressStatus, UndoProgress, UndoStatus};
use std::collections::HashMap;
use std::path::Path;

fn write_live(sd: &Path, machine: &str, body: &str) {
    let dir = sd.join(machine);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("state.lock.yaml"), body).unwrap();
}

fn read_live(sd: &Path, machine: &str) -> String {
    std::fs::read_to_string(sd.join(machine).join("state.lock.yaml")).unwrap()
}

fn write_partial_progress(sd: &Path, machine: &str, from: u32, to: u32) {
    let mut resources = HashMap::new();
    resources.insert(
        "nginx".to_string(),
        ResourceProgress {
            status: ResourceProgressStatus::Pending,
            at: None,
        },
    );
    let progress = UndoProgress {
        generation_from: from,
        generation_to: to,
        started_at: "2026-01-01T00:00:00Z".to_string(),
        status: UndoStatus::Partial,
        resources,
    };
    write_undo_progress(sd, machine, &progress);
}

#[test]
fn snapshot_save_skips_existing_generations_and_dot_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "m", "v1");
    std::fs::create_dir_all(sd.join(".snapshots")).unwrap();
    std::fs::write(sd.join(".snapshots/keep.txt"), "hidden").unwrap();
    assert_eq!(create_generation(sd, None).unwrap(), 0);
    assert!(sd.join("generations/0").is_dir());

    cmd_snapshot_save("s2", sd).unwrap();
    assert!(sd.join("snapshots/s2/m/state.lock.yaml").is_file());
    assert!(!sd.join("snapshots/s2/generations").exists());
    assert!(!sd.join("snapshots/s2/.snapshots").exists());
    assert!(!sd.join("snapshots/s2/snapshots").exists());
}

#[test]
fn snapshot_restore_keeps_post_snapshot_generations_and_ignores_legacy_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "m", "v1");
    std::fs::create_dir_all(sd.join(".snapshots")).unwrap();
    std::fs::write(sd.join(".snapshots/keep.txt"), "hidden").unwrap();

    cmd_snapshot_save("s1", sd).unwrap();
    write_live(sd, "m", "v2");
    assert_eq!(create_generation(sd, None).unwrap(), 0);
    write_live(sd, "m", "v3");
    assert_eq!(create_generation(sd, None).unwrap(), 1);

    // Seed legacy preserved directories inside the snapshot to prove restore skips them.
    for (rel, body) in [
        ("snapshots/s1/generations/0/stale.txt", "stale-gen"),
        ("snapshots/s1/snapshots/stale/x.txt", "stale-snap"),
        ("snapshots/s1/.snapshots/stale.txt", "stale-dot"),
    ] {
        let p = sd.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    cmd_snapshot_restore("s1", sd, true).unwrap();
    assert_eq!(read_live(sd, "m"), "v1");
    assert_eq!(current_generation(&sd.join("generations")), Some(1));
    assert!(!sd.join("generations/0/stale.txt").exists());
    assert!(!sd.join("snapshots/stale").exists());
    assert!(!sd.join(".snapshots/stale.txt").exists());
    assert_eq!(
        std::fs::read_to_string(sd.join(".snapshots/keep.txt")).unwrap(),
        "hidden"
    );

    rollback_to_generation(sd, 0, true).unwrap();
    assert_eq!(read_live(sd, "m"), "v2");
}

#[test]
fn rollback_to_generation_rechecks_source_under_locks_without_wiping_state() {
    // Case 1: generation deleted after locks are acquired.
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "m", "v1");
    assert_eq!(create_generation(sd, None).unwrap(), 0);
    write_live(sd, "m", "live-v2");

    let err = rollback_to_generation_hook(sd, 0, true, || {
        assert!(sd.join(".forjar.lock").exists(), "root lock must be held");
        assert!(
            sd.join("m/.forjar.lock").exists(),
            "machine lock must be held"
        );
        std::fs::remove_dir_all(sd.join("generations/0")).unwrap();
    })
    .unwrap_err()
    .into_message();
    assert!(err.contains("generation 0 does not exist"), "got: {err}");
    assert_eq!(read_live(sd, "m"), "live-v2");

    // Case 2: generation replaced with a regular file after locks are acquired
    // (fresh tempdir so `.forjar.lock` existence is strictly non-vacuous).
    let dir2 = tempfile::tempdir().unwrap();
    let sd2 = dir2.path();
    write_live(sd2, "m", "v1");
    assert_eq!(create_generation(sd2, None).unwrap(), 0);
    write_live(sd2, "m", "live-v3");
    let err2 = rollback_to_generation_hook(sd2, 0, true, || {
        assert!(sd2.join(".forjar.lock").exists(), "root lock must be held");
        std::fs::remove_dir_all(sd2.join("generations/0")).unwrap();
        std::fs::write(sd2.join("generations/0"), "not-a-dir").unwrap();
    })
    .unwrap_err()
    .into_message();
    assert!(err2.contains("generation 0 does not exist"), "got: {err2}");
    assert_eq!(read_live(sd2, "m"), "live-v3");
}

fn write_global_lock(sd: &Path, stacks: &[&str]) {
    let mut yaml = String::from(
        "schema: \"1.1\"\nname: stack-a\nlast_apply: \"2026-01-01T00:00:00Z\"\n\
         generator: forjar test\nmachines: {}\nstacks:\n",
    );
    for stack in stacks {
        yaml.push_str(&format!(
            "  {stack}:\n    last_apply: \"2026-01-01T00:00:00Z\"\n    \
             generator: forjar test\n    machines: [m]\n"
        ));
    }
    std::fs::write(sd.join("forjar.lock.yaml"), yaml).unwrap();
}

#[test]
fn rollback_to_generation_rechecks_multi_stack_under_locks() {
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "m", "v1");
    assert_eq!(create_generation(sd, None).unwrap(), 0);
    write_live(sd, "m", "live-v2");
    write_global_lock(sd, &["stack-a"]);

    let err = rollback_to_generation_hook(sd, 0, true, || {
        assert!(sd.join(".forjar.lock").exists(), "root lock must be held");
        write_global_lock(sd, &["stack-a", "stack-b"]);
    })
    .unwrap_err()
    .into_message();
    assert!(
        err.contains("stack-b"),
        "expected multi-stack refusal, got: {err}"
    );
    assert_eq!(read_live(sd, "m"), "live-v2");
}

#[test]
fn snapshot_restore_rechecks_source_under_locks_without_wiping_state() {
    // Case 1: snapshot deleted after locks are acquired.
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "m", "v1");
    cmd_snapshot_save("s1", sd).unwrap();
    write_live(sd, "m", "live-v2");

    let err = snapshot_restore_hook("s1", sd, true, || {
        assert!(sd.join(".forjar.lock").exists(), "root lock must be held");
        assert!(
            sd.join("m/.forjar.lock").exists(),
            "machine lock must be held"
        );
        std::fs::remove_dir_all(sd.join("snapshots/s1")).unwrap();
    })
    .unwrap_err()
    .into_message();
    assert!(err.contains("snapshot 's1' does not exist"), "got: {err}");
    assert_eq!(read_live(sd, "m"), "live-v2");

    // Case 2: snapshot replaced with a regular file after locks are acquired
    // (fresh tempdir so `.forjar.lock` existence is strictly non-vacuous).
    let dir2 = tempfile::tempdir().unwrap();
    let sd2 = dir2.path();
    write_live(sd2, "m", "v1");
    cmd_snapshot_save("s2", sd2).unwrap();
    write_live(sd2, "m", "live-v3");
    let err2 = snapshot_restore_hook("s2", sd2, true, || {
        assert!(sd2.join(".forjar.lock").exists(), "root lock must be held");
        std::fs::remove_dir_all(sd2.join("snapshots/s2")).unwrap();
        std::fs::write(sd2.join("snapshots/s2"), "not-a-dir").unwrap();
    })
    .unwrap_err()
    .into_message();
    assert!(err2.contains("snapshot 's2' does not exist"), "got: {err2}");
    assert_eq!(read_live(sd2, "m"), "live-v3");
}

#[test]
fn undo_resume_refuses_missing_snapshot_before_acquiring_locks() {
    let cfg_dir = tempfile::tempdir().unwrap();
    let state_dir = tempfile::tempdir().unwrap();
    let sd = state_dir.path();
    let cfg_path = cfg_dir.path().join("forjar.yaml");
    std::fs::write(
        &cfg_path,
        "version: '1.0'\nname: t\nmachines:\n  web:\n    hostname: w\n    addr: 127.0.0.1\nresources: {}\n",
    )
    .unwrap();
    write_live(sd, "web", "v1");
    std::fs::create_dir_all(sd.join("generations/1")).unwrap();
    write_partial_progress(sd, "web", 2, 1);

    // Hold the machine lock on another thread; if `cmd_undo_resume` tried to
    // acquire locks before reading the snapshot, it would fail on the lock.
    let _held = crate::core::state::hold_machine_locks(sd, &["web".to_string()], false).unwrap();
    std::thread::scope(|s| {
        let err = s
            .spawn(|| {
                assert!(
                    crate::core::state::hold_every_machine(sd).is_err(),
                    "negative control: lock must block hold_every_machine while held"
                );
                cmd_undo_resume(&cfg_path, sd, None, false, true).unwrap_err()
            })
            .join()
            .unwrap();
        assert!(
            err.contains("records no config"),
            "must refuse missing snapshot before taking locks; got: {err}"
        );
    });
}

#[test]
fn undo_resume_rechecks_and_rereads_snapshot_under_locks() {
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "web", "v1");
    let snap = sd.join("generations/1/.applied-config.yaml");
    std::fs::create_dir_all(snap.parent().unwrap()).unwrap();
    std::fs::write(&snap, "version: '1.0'\nname: before\n").unwrap();

    // Case 1: snapshot deleted after locks are acquired.
    let err = lock_and_load_resume_snapshot_hook(sd, 1, || {
        assert!(
            sd.join("web/.forjar.lock").exists(),
            "machine lock must be held"
        );
        std::fs::remove_file(&snap).unwrap();
    })
    .unwrap_err()
    .into_message();
    assert!(err.contains("records no config"), "got: {err}");

    // Case 2: snapshot updated before re-read returns the fresh post-lock body
    // (fresh tempdir so `web/.forjar.lock` existence is strictly non-vacuous).
    let dir2 = tempfile::tempdir().unwrap();
    let sd2 = dir2.path();
    write_live(sd2, "web", "v1");
    let snap2 = sd2.join("generations/1/.applied-config.yaml");
    std::fs::create_dir_all(snap2.parent().unwrap()).unwrap();
    std::fs::write(&snap2, "version: '1.0'\nname: stale\n").unwrap();
    let (_guard, body) = lock_and_load_resume_snapshot_hook(sd2, 1, || {
        assert!(
            sd2.join("web/.forjar.lock").exists(),
            "machine lock must be held"
        );
        std::fs::write(&snap2, "version: '1.0'\nname: fresh\n").unwrap();
    })
    .unwrap();
    assert!(
        body.contains("name: fresh"),
        "expected post-lock body, got: {body}"
    );
}

#[test]
fn snapshot_commands_reject_invalid_names_without_touching_state() {
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "m", "live");
    assert_eq!(create_generation(sd, None).unwrap(), 0);

    for bad in ["", ".", "..", "../generations", "a/b", "a\\b"] {
        assert!(
            cmd_snapshot_save(bad, sd)
                .unwrap_err()
                .contains("invalid snapshot name"),
            "save accepted {bad:?}"
        );
        assert!(
            cmd_snapshot_restore(bad, sd, true)
                .unwrap_err()
                .contains("invalid snapshot name"),
            "restore accepted {bad:?}"
        );
        assert!(
            cmd_snapshot_delete(bad, sd)
                .unwrap_err()
                .contains("invalid snapshot name"),
            "delete accepted {bad:?}"
        );
    }
    assert_eq!(read_live(sd, "m"), "live");
    assert!(sd.join("generations/0").is_dir());
}

#[cfg(unix)]
#[test]
fn top_level_symlink_sources_refused_without_wiping_live_state() {
    use std::os::unix::fs::symlink;

    // Pre-lock and post-lock symlinked snapshot root `snapshots/s1 -> ..`
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "m", "live-v1");
    std::fs::create_dir_all(sd.join("snapshots")).unwrap();
    symlink("..", sd.join("snapshots/s1")).unwrap();
    let err = cmd_snapshot_restore("s1", sd, true).unwrap_err();
    assert!(err.contains("snapshot 's1' does not exist"), "got: {err}");
    assert_eq!(read_live(sd, "m"), "live-v1");

    // Pre-lock symlinked generation root `generations/0 -> ..`
    let dir2 = tempfile::tempdir().unwrap();
    let sd2 = dir2.path();
    write_live(sd2, "m", "live-v2");
    std::fs::create_dir_all(sd2.join("generations")).unwrap();
    symlink("..", sd2.join("generations/0")).unwrap();
    let err2 = rollback_to_generation(sd2, 0, true).unwrap_err();
    assert!(err2.contains("generation 0 does not exist"), "got: {err2}");
    assert_eq!(read_live(sd2, "m"), "live-v2");

    // Post-lock replacement of snapshot and generation with symlinks
    let dir3 = tempfile::tempdir().unwrap();
    let sd3 = dir3.path();
    write_live(sd3, "m", "v1");
    cmd_snapshot_save("s1", sd3).unwrap();
    assert_eq!(create_generation(sd3, None).unwrap(), 0);
    write_live(sd3, "m", "live-v3");
    let err3 = snapshot_restore_hook("s1", sd3, true, || {
        std::fs::remove_dir_all(sd3.join("snapshots/s1")).unwrap();
        symlink("..", sd3.join("snapshots/s1")).unwrap();
    })
    .unwrap_err()
    .into_message();
    assert!(err3.contains("snapshot 's1' does not exist"), "got: {err3}");
    assert_eq!(read_live(sd3, "m"), "live-v3");

    let err4 = rollback_to_generation_hook(sd3, 0, true, || {
        std::fs::remove_dir_all(sd3.join("generations/0")).unwrap();
        symlink("..", sd3.join("generations/0")).unwrap();
    })
    .unwrap_err()
    .into_message();
    assert!(err4.contains("generation 0 does not exist"), "got: {err4}");
    assert_eq!(read_live(sd3, "m"), "live-v3");
}

#[cfg(unix)]
#[test]
fn copy_dir_skip_ignores_symlink_cycles() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "m", "v1");
    symlink(sd.join("m"), sd.join("m/loop")).unwrap();

    cmd_snapshot_save("s1", sd).unwrap();
    assert!(!sd.join("snapshots/s1/m/loop").exists());
    symlink(sd.join("snapshots/s1/m"), sd.join("snapshots/s1/m/loop")).unwrap();

    write_live(sd, "m", "v2");
    cmd_snapshot_restore("s1", sd, true).unwrap();
    assert_eq!(read_live(sd, "m"), "v1");
    assert!(!sd.join("m/loop").exists());
}

#[test]
fn undo_resume_refuses_partial_target_drift_under_locks() {
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "a", "v1");
    write_live(sd, "b", "v1");
    let snap = sd.join("generations/1/.applied-config.yaml");
    std::fs::create_dir_all(snap.parent().unwrap()).unwrap();
    std::fs::write(&snap, "version: '1.0'\nname: t\n").unwrap();
    write_partial_progress(sd, "a", 2, 1);
    write_partial_progress(sd, "b", 2, 1);
    let machines = vec!["a".to_string(), "b".to_string()];

    // Drift machine "a" from gen 1 -> gen 2 while "b" stays at gen 1.
    let (_guard, _body) = lock_and_load_resume_snapshot_hook(sd, 1, || {
        write_partial_progress(sd, "a", 3, 2);
    })
    .unwrap();
    let err = recheck_resume_target(sd, &machines, 1, &machines)
        .unwrap_err()
        .into_message();
    assert!(
        err.contains("conflicting partial undo targets"),
        "expected conflicting targets error, got: {err}"
    );

    // Drift both machines together to gen 2 -> refused as target drift.
    write_partial_progress(sd, "b", 3, 2);
    let err2 = recheck_resume_target(sd, &machines, 1, &machines)
        .unwrap_err()
        .into_message();
    assert!(
        err2.contains("partial undo target changed under locks"),
        "got: {err2}"
    );
}

#[test]
fn undo_resume_refuses_multi_stack_under_locks() {
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "web", "v1");
    write_global_lock(sd, &["stack-a"]);
    let snap = sd.join("generations/1/.applied-config.yaml");
    std::fs::create_dir_all(snap.parent().unwrap()).unwrap();
    std::fs::write(&snap, "version: '1.0'\nname: t\n").unwrap();

    let err = lock_and_load_resume_snapshot_hook(sd, 1, || {
        write_global_lock(sd, &["stack-a", "stack-b"]);
    })
    .unwrap_err()
    .into_message();
    assert!(
        err.contains("stack-b"),
        "expected multi-stack refusal under locks, got: {err}"
    );
}
