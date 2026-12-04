//! PMAT-919: per-machine state locks. Two applies to DIFFERENT machines must
//! proceed concurrently; two to the SAME machine serialize (or time out with an
//! error naming holder pid + machine + age).

use super::machine_lock::*;
use std::time::Duration;

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn different_machines_proceed_concurrently() {
    let dir = tempfile::tempdir().unwrap();
    acquire_machine_locks(dir.path(), &names(&["intel"]), Duration::ZERO).unwrap();
    // A hung intel apply must not block lambda.
    acquire_machine_locks(dir.path(), &names(&["lambda"]), Duration::ZERO).unwrap();
    release_machine_locks(dir.path(), &names(&["intel"]));
    release_machine_locks(dir.path(), &names(&["lambda"]));
    assert!(!machine_lock_path(dir.path(), "intel").exists());
}

#[test]
fn same_machine_is_refused_and_error_names_holder() {
    let dir = tempfile::tempdir().unwrap();
    acquire_machine_locks(dir.path(), &names(&["intel"]), Duration::ZERO).unwrap();
    let err = acquire_machine_locks(dir.path(), &names(&["intel"]), Duration::ZERO).unwrap_err();
    assert!(
        err.contains(&format!("PID {}", std::process::id())),
        "{err}"
    );
    assert!(err.contains("machine 'intel'"), "{err}");
    assert!(err.contains("held for"), "{err}");
    assert!(err.contains("--force-unlock"), "{err}");
    release_machine_locks(dir.path(), &names(&["intel"]));
}

#[test]
fn same_machine_queues_until_holder_releases() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().to_path_buf();
    acquire_machine_locks(&p, &names(&["intel"]), Duration::ZERO).unwrap();
    let p2 = p.clone();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        release_machine_locks(&p2, &names(&["intel"]));
    });
    acquire_machine_locks(&p, &names(&["intel"]), Duration::from_secs(10)).unwrap();
    h.join().unwrap();
    release_machine_locks(&p, &names(&["intel"]));
}

#[test]
fn queue_times_out_when_holder_never_releases() {
    let dir = tempfile::tempdir().unwrap();
    acquire_machine_locks(dir.path(), &names(&["intel"]), Duration::ZERO).unwrap();
    let t = std::time::Instant::now();
    let err = acquire_machine_locks(dir.path(), &names(&["intel"]), Duration::from_millis(400))
        .unwrap_err();
    assert!(t.elapsed() >= Duration::from_millis(350));
    assert!(err.contains("machine 'intel'"), "{err}");
    release_machine_locks(dir.path(), &names(&["intel"]));
}

#[test]
fn partial_acquire_rolls_back() {
    let dir = tempfile::tempdir().unwrap();
    acquire_machine_locks(dir.path(), &names(&["lambda"]), Duration::ZERO).unwrap();
    // intel is free, lambda held: asking for both must fail AND not leave intel locked.
    assert!(
        acquire_machine_locks(dir.path(), &names(&["intel", "lambda"]), Duration::ZERO).is_err()
    );
    assert!(!machine_lock_path(dir.path(), "intel").exists());
    release_machine_locks(dir.path(), &names(&["lambda"]));
}

#[test]
fn stale_machine_lock_is_reaped() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        machine_lock_path(dir.path(), "intel"),
        "pid: 4294967\nmachine: intel\n",
    )
    .unwrap();
    acquire_machine_locks(dir.path(), &names(&["intel"]), Duration::ZERO).unwrap();
    release_machine_locks(dir.path(), &names(&["intel"]));
}

#[test]
fn probe_sees_only_requested_machines() {
    let dir = tempfile::tempdir().unwrap();
    // a lock held by a live PID that is not us (pid 1 = init)
    std::fs::write(
        machine_lock_path(dir.path(), "intel"),
        "pid: 1\nmachine: intel\n",
    )
    .unwrap();
    assert!(locked_machines_by_other_live_pid(dir.path(), &names(&["lambda"])).is_none());
    let m = locked_machines_by_other_live_pid(dir.path(), &names(&["lambda", "intel"])).unwrap();
    assert!(m.contains("PID 1") && m.contains("machine 'intel'"), "{m}");
}

#[test]
fn any_probe_and_force_unlock_cover_machine_locks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        machine_lock_path(dir.path(), "intel"),
        "pid: 1\nmachine: intel\n",
    )
    .unwrap();
    assert!(any_machine_lock_held_by_other_live_pid(dir.path()).is_some());
    force_unlock_machine_locks(dir.path()).unwrap();
    assert!(any_machine_lock_held_by_other_live_pid(dir.path()).is_none());
}

#[test]
fn machine_names_cannot_escape_state_dir() {
    let dir = tempfile::tempdir().unwrap();
    let p = machine_lock_path(dir.path(), "../evil/x");
    assert_eq!(p.parent().unwrap(), dir.path());
}

#[test]
fn wait_secs_parse() {
    assert_eq!(lock_wait_from(None), Duration::ZERO);
    assert_eq!(lock_wait_from(Some("30")), Duration::from_secs(30));
    assert_eq!(lock_wait_from(Some("junk")), Duration::ZERO);
}

#[test]
fn lock_for_apply_force_clears_a_hung_holder_and_locks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        machine_lock_path(dir.path(), "intel"),
        "pid: 1\nmachine: intel\n",
    )
    .unwrap();
    assert!(lock_for_apply(dir.path(), &names(&["intel"]), false).is_err());
    lock_for_apply(dir.path(), &names(&["intel"]), true).unwrap();
    release_machine_locks(dir.path(), &names(&["intel"]));
}

#[test]
fn wait_from_env_defaults_to_zero() {
    std::env::remove_var("FORJAR_LOCK_WAIT_SECS");
    assert_eq!(lock_wait_from_env(), Duration::ZERO);
}

#[test]
fn missing_state_dir_is_benign_and_uncreatable_dir_errors() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nope");
    assert!(any_machine_lock_held_by_other_live_pid(&missing).is_none());
    force_unlock_machine_locks(&missing).unwrap();
    // a regular file where the state dir should be => create_dir_all fails
    let file = dir.path().join("f");
    std::fs::write(&file, "x").unwrap();
    let err = acquire_machine_locks(&file.join("sub"), &names(&["a"]), Duration::ZERO).unwrap_err();
    assert!(err.contains("cannot create state dir"), "{err}");
}

#[test]
fn unwritable_lock_slot_errors_instead_of_looping() {
    let dir = tempfile::tempdir().unwrap();
    // a directory squatting on the lock path: create_new => AlreadyExists, read => error
    std::fs::create_dir(machine_lock_path(dir.path(), "intel")).unwrap();
    assert!(acquire_machine_locks(dir.path(), &names(&["intel"]), Duration::ZERO).is_err());
}
