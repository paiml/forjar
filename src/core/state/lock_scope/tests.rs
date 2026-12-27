use super::*;

/// FJ-LOCK-001 (#1307, slice of #920): locks are per machine. While one machine's
/// lock is held, another machine in the same state dir still locks, and the same
/// machine still refuses. The holder is the test thread; the checks run on a
/// second thread so the per-thread re-entrancy in `hold_paths` cannot hide a refusal.
#[test]
fn test_fj_lock_001_per_machine_locks_are_independent() {
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path().to_path_buf();
    let alpha = hold_machine_locks(&sd, &["alpha".to_string()], false).unwrap();
    let sd2 = sd.clone();
    let (beta_locked, alpha_refused) = std::thread::spawn(move || {
        let beta = hold_machine_locks(&sd2, &["beta".to_string()], false).is_ok();
        let alpha_again = hold_machine_locks(&sd2, &["alpha".to_string()], false).is_err();
        (beta, alpha_again)
    })
    .join()
    .unwrap();
    assert!(beta_locked, "beta must lock while alpha is held");
    assert!(alpha_refused, "alpha must refuse while it is held");
    drop(alpha);
}

/// Runs `f` as another forjar would: on a thread that holds no lock.
fn elsewhere<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| s.spawn(f).join().unwrap())
}

fn lock_of(sd: &Path, machine: &str) -> [PathBuf; 1] {
    let path = machine_lock_path(sd, machine).unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    [path]
}

/// #920: a restore sees no state of `new`, so it holds no lock of its own; the
/// root lock must keep an `apply` of it out, and let it in again afterwards.
#[test]
fn falsify_920_a_whole_state_hold_keeps_a_new_machine_out() {
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    let new = lock_of(sd, "new");
    let whole = hold_every_machine(sd).unwrap();
    let take = |wait| hold_beside_no_restore(sd, &new, false, wait);
    let refused = elsewhere(|| take(Duration::ZERO).unwrap_err());
    assert!(refused.contains("locked by PID"), "{refused}");
    assert!(!new[0].exists(), "a refused apply left its lock");
    // The holder itself may take it: `undo` replays an apply.
    drop(take(Duration::ZERO).unwrap());
    std::thread::scope(|s| {
        let waiting = s.spawn(|| take(Duration::from_secs(20)).map(|g| g.is_intact()));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!waiting.is_finished(), "it did not wait");
        drop(whole);
        assert_eq!(waiting.join().unwrap(), Ok(true));
    });
}

/// The other order: a machine lock without any state, taken first.
#[test]
fn falsify_920_a_whole_state_hold_is_refused_beside_a_new_machine() {
    let dir = tempfile::tempdir().unwrap();
    let new = lock_of(dir.path(), "new");
    let apply = hold_beside_no_restore(dir.path(), &new, false, Duration::ZERO).unwrap();
    assert!(elsewhere(|| hold_every_machine(dir.path()).is_err()));
    assert!(!process_lock_path(dir.path()).exists(), "root lock left");
    assert!(apply.is_intact());
}

/// `state-encrypt` leaves `state.lock.yaml.age` in the place of the state.
#[test]
fn falsify_920_an_encrypted_machine_is_held_too() {
    let dir = tempfile::tempdir().unwrap();
    let [lock] = lock_of(dir.path(), "m");
    std::fs::write(lock.with_file_name("state.lock.yaml.age"), "x").unwrap();
    let _whole = hold_every_machine(dir.path()).unwrap();
    assert!(lock.exists());
}

/// `apply --rollback-on-failure` holds `b` and wants every lock. Who holds `a`
/// may wait for `b`, so waiting here would stop both until the time is up.
#[test]
fn falsify_920_who_holds_a_lock_does_not_wait_for_every_other() {
    let dir = tempfile::tempdir().unwrap();
    let sd = dir.path();
    let (a, b) = (lock_of(sd, "a"), lock_of(sd, "b"));
    let _b = hold_paths(&b, false, Duration::ZERO).unwrap();
    std::thread::scope(|s| {
        let (tx, rx) = std::sync::mpsc::channel();
        let (done, wait) = std::sync::mpsc::channel::<()>();
        s.spawn(move || {
            let _a = hold_paths(&a, false, Duration::ZERO).unwrap();
            tx.send(()).unwrap();
            let _ = wait.recv();
        });
        rx.recv().unwrap();
        let start = Instant::now();
        assert!(hold_every_machine_within(sd, Duration::from_secs(20)).is_err());
        assert!(start.elapsed() < Duration::from_secs(5), "it waited");
        drop(done);
    });
}

/// From the review of #2493: a refused `apply` of a new machine leaves no folder.
#[test]
fn falsify_920_a_refused_new_machine_leaves_no_folder() {
    let dir = tempfile::tempdir().unwrap();
    let new = ["new".to_string()];
    let whole = hold_every_machine(dir.path()).unwrap();
    assert!(elsewhere(
        || hold_machine_locks(dir.path(), &new, false).is_err()
    ));
    assert!(!dir.path().join("new").exists());
    drop(whole);
    assert!(hold_machine_locks(dir.path(), &new, false).is_ok());
    // Refused because of another machine, after its own folder was made.
    let _busy = hold_machine_locks(dir.path(), &["other".to_string()], false).unwrap();
    let both = ["first".to_string(), "other".to_string()];
    assert!(elsewhere(
        || hold_machine_locks(dir.path(), &both, false).is_err()
    ));
    assert!(!dir.path().join("first").exists());
}

/// From the review of #2493: `undo` holds the root lock and holds all again for
/// the restore, while an `apply` of a new machine is about to step back.
#[test]
fn falsify_920_a_second_whole_hold_is_not_stopped_by_who_steps_back() {
    let dir = tempfile::tempdir().unwrap();
    let new = lock_of(dir.path(), "new");
    let _whole = hold_every_machine(dir.path()).unwrap();
    std::fs::write(
        &new[0],
        super::super::lock_info::LockInfo::current().render(),
    )
    .unwrap();
    let _again = hold_every_machine(dir.path()).expect("the root lock is held already");
}
