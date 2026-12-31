//! Additional regression tests for #2517: readability preflight before wipe,
//! global-lock serialization of `snapshot save`/`delete`, and symlinked parent/
//! snapshot config refusal.

use super::generation::{create_generation, rollback_to_generation_hook};
use super::snapshot::{
    cmd_snapshot_delete, cmd_snapshot_save, snapshot_restore_hook,
};
use super::undo_replay::lock_and_load_resume_snapshot_hook;
use std::path::Path;

fn write_live(sd: &Path, machine: &str, body: &str) {
    let dir = sd.join(machine);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("state.lock.yaml"), body).unwrap();
}

fn read_live(sd: &Path, machine: &str) -> String {
    std::fs::read_to_string(sd.join(machine).join("state.lock.yaml")).unwrap()
}

#[cfg(unix)]
fn enforces_chmod_zero(dir: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let probe = dir.join(".chmod-probe");
    std::fs::write(&probe, "x").unwrap();
    std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o000)).unwrap();
    let blocked = std::fs::File::open(&probe).is_err();
    let _ = std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o644));
    let _ = std::fs::remove_file(&probe);
    blocked
}

#[cfg(unix)]
#[test]
fn unreadable_nested_entry_refused_before_wiping_live_state() {
    use std::os::unix::fs::PermissionsExt;

    let probe_dir = tempfile::tempdir().unwrap();
    if !enforces_chmod_zero(probe_dir.path()) {
        return;
    }

    // Snapshot restore: nested file chmod 0o000 fails preflight without wiping live state.
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "m", "v1");
    cmd_snapshot_save("s1", sd).unwrap();
    write_live(sd, "m", "live-v2");
    let snap_file = sd.join("snapshots/s1/m/state.lock.yaml");
    std::fs::set_permissions(&snap_file, std::fs::Permissions::from_mode(0o000)).unwrap();
    let err = snapshot_restore_hook("s1", sd, true, || {})
        .unwrap_err()
        .into_message();
    let _ = std::fs::set_permissions(&snap_file, std::fs::Permissions::from_mode(0o644));
    assert!(err.contains("cannot read"), "got: {err}");
    assert_eq!(read_live(sd, "m"), "live-v2");

    // Generation rollback: nested subdir chmod 0o000 fails preflight without wiping live state.
    let dir2 = tempfile::tempdir().unwrap();
    let sd2 = dir2.path();
    write_live(sd2, "m", "v1");
    assert_eq!(create_generation(sd2, None).unwrap(), 0);
    write_live(sd2, "m", "live-v3");
    let gen_subdir = sd2.join("generations/0/m");
    std::fs::set_permissions(&gen_subdir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let err2 = rollback_to_generation_hook(sd2, 0, true, || {})
        .unwrap_err()
        .into_message();
    let _ = std::fs::set_permissions(&gen_subdir, std::fs::Permissions::from_mode(0o755));
    assert!(err2.contains("cannot read"), "got: {err2}");
    assert_eq!(read_live(sd2, "m"), "live-v3");
}

#[test]
fn snapshot_delete_and_save_wait_for_global_lock() {
    // `cmd_snapshot_delete` waits while `hold_global_lock` is held.
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "m", "v1");
    cmd_snapshot_save("s1", sd).unwrap();
    let global = crate::core::state::hold_global_lock(sd).unwrap();
    std::thread::scope(|s| {
        let del = s.spawn(|| cmd_snapshot_delete("s1", sd));
        std::thread::sleep(std::time::Duration::from_millis(250));
        assert!(
            sd.join("snapshots/s1").exists(),
            "snapshot delete did not wait for global lock"
        );
        drop(global);
        del.join().unwrap().unwrap();
    });
    assert!(!sd.join("snapshots/s1").exists());

    // `cmd_snapshot_save` waits while `hold_global_lock` is held.
    let dir2 = tempfile::tempdir().unwrap();
    let sd2 = dir2.path();
    write_live(sd2, "m", "v1");
    let global2 = crate::core::state::hold_global_lock(sd2).unwrap();
    std::thread::scope(|s| {
        let save = s.spawn(|| cmd_snapshot_save("s2", sd2));
        std::thread::sleep(std::time::Duration::from_millis(250));
        assert!(
            !sd2.join("snapshots/s2").exists(),
            "snapshot save did not wait for global lock"
        );
        drop(global2);
        save.join().unwrap().unwrap();
    });
    assert!(sd2.join("snapshots/s2/m/state.lock.yaml").is_file());
}

#[cfg(unix)]
#[test]
fn symlinked_parent_and_applied_config_refused() {
    use std::os::unix::fs::symlink;

    // Symlinked `.applied-config.yaml` rejected by `lock_and_load_resume_snapshot_hook`.
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    write_live(sd, "web", "v1");
    let outside = dir.path().join("outside.yaml");
    std::fs::write(&outside, "version: '1.0'\nname: outside\n").unwrap();
    std::fs::create_dir_all(sd.join("generations/1")).unwrap();
    symlink(&outside, sd.join("generations/1/.applied-config.yaml")).unwrap();
    let err = lock_and_load_resume_snapshot_hook(sd, 1, || {})
        .unwrap_err()
        .into_message();
    assert!(err.contains("records no config"), "got: {err}");

    // Symlinked `snapshots/` parent rejected by `cmd_snapshot_delete`.
    let dir2 = tempfile::tempdir().unwrap();
    let sd2 = dir2.path();
    let target = dir2.path().join("real-snaps");
    std::fs::create_dir_all(target.join("s1")).unwrap();
    symlink(&target, sd2.join("snapshots")).unwrap();
    let err2 = cmd_snapshot_delete("s1", sd2).unwrap_err();
    assert!(err2.contains("snapshot 's1' does not exist"), "got: {err2}");
    assert!(target.join("s1").is_dir());
}
