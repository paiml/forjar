//! #920: `destroy` writes the same state as `apply`, so it takes the same lock.
//!
//! On 1.38.0 a `destroy` during an `apply` removed the file, both exited 0 and
//! the state still listed it. Real processes; they wait for files, not for time.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// A file and then a task that says `started` and waits for `go`, on `slow`;
/// one file on `other`.
struct Fx {
    dir: tempfile::TempDir,
}

impl Fx {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().display();
        let yaml = format!(
            r#"version: "1.0"
name: lock920
policy: {{snapshot_generations: 9}}
machines:
  slow: {{hostname: localhost, addr: 127.0.0.1}}
  other: {{hostname: localhost, addr: 127.0.0.1}}
resources:
  f: {{type: file, machine: slow, path: "{d}/f.txt", content: "f"}}
  t:
    type: task
    machine: slow
    depends_on: [f]
    command: "touch {d}/started; while [ -e {d}/started ] && [ ! -e {d}/go ]; do sleep 0.05; done"
    completion_check: "test -e {d}/go"
  o: {{type: file, machine: other, path: "{d}/o.txt", content: "o"}}
"#
        );
        std::fs::write(dir.path().join("forjar.yaml"), yaml).unwrap();
        Fx { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn forjar(&self, verb: &str, machine: &str) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_forjar"));
        c.args([verb, "--yes", "-m", machine, "-f"])
            .arg(self.path("forjar.yaml"))
            .arg("--state-dir")
            .arg(self.path("state"))
            .stdin(Stdio::null());
        c
    }

    fn run(&self, verb: &str, machine: &str) -> Output {
        self.forjar(verb, machine).output().unwrap()
    }
    /// An `apply` of `slow` that is inside its task when this returns.
    fn apply_in_progress(&self) -> Child {
        let mut child = self
            .forjar("apply", "slow")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        wait_for(&self.path("started"), &mut child);
        child
    }

    fn release(&self) {
        std::fs::write(self.path("go"), "").unwrap();
    }
    fn state(&self) -> String {
        std::fs::read_to_string(self.path("state/slow/state.lock.yaml")).unwrap_or_default()
    }
}

/// A failed assertion must not leave a task waiting: it ends when `go` appears
/// or when the folder is gone.
impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::write(self.path("go"), "");
    }
}

fn wait_for(path: &Path, child: &mut Child) {
    let end = Instant::now() + Duration::from_secs(60);
    while !path.exists() {
        assert!(child.try_wait().unwrap().is_none(), "ended too early");
        assert!(Instant::now() < end, "{} never appeared", path.display());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn text(out: &Output) -> String {
    String::from_utf8_lossy(&[&out.stdout[..], &out.stderr[..]].concat()).into_owned()
}

#[test]
fn destroy_during_an_apply_is_refused_and_removes_nothing() {
    let fx = Fx::new();
    let mut apply = fx.apply_in_progress();

    let out = fx.run("destroy", "slow");
    assert_eq!(out.status.code(), Some(1), "destroy ran: {}", text(&out));
    let held = format!("locked by PID {}", apply.id());
    assert!(text(&out).contains(&held), "no owner: {}", text(&out));
    assert!(fx.path("f.txt").exists(), "a refused destroy removed f");

    // Another machine is another lock.
    assert!(fx.run("apply", "other").status.success());
    let out = fx.run("destroy", "other");
    assert!(out.status.success(), "{}", text(&out));
    assert!(!fx.path("o.txt").exists());

    fx.release();
    assert!(apply.wait().unwrap().success());
    assert!(fx.state().contains("  f:"), "state: {}", fx.state());
    let out = fx.run("destroy", "slow");
    assert!(out.status.success(), "{}", text(&out));
    assert!(!fx.path("f.txt").exists() && fx.state().is_empty());
}

/// `other` is locked before `slow` is refused; that lock must be given back.
#[test]
fn a_destroy_refused_on_one_machine_gives_back_the_locks_of_the_others() {
    let fx = Fx::new();
    assert!(fx.run("apply", "other").status.success());
    let mut apply = fx.apply_in_progress();

    let mut all = Command::new(env!("CARGO_BIN_EXE_forjar"));
    all.args(["destroy", "--yes", "-f"])
        .arg(fx.path("forjar.yaml"));
    all.arg("--state-dir").arg(fx.path("state"));
    let out = all.stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "destroy ran: {}", text(&out));
    assert!(fx.path("f.txt").exists() && fx.path("o.txt").exists());
    assert!(!fx.path("state/other/.forjar.lock").exists());
    assert!(fx.path("state/slow/.forjar.lock").exists());

    fx.release();
    assert!(apply.wait().unwrap().success());
}

#[test]
fn destroy_after_a_crashed_apply_clears_the_stale_lock() {
    let fx = Fx::new();
    let mut apply = fx.apply_in_progress();
    apply.kill().unwrap();
    apply.wait().unwrap();
    let lock = fx.path("state/slow/.forjar.lock");
    assert!(lock.exists(), "kill -9 must leave the lock behind");

    let out = fx.run("destroy", "slow");
    assert!(out.status.success(), "{}", text(&out));
    assert!(!fx.path("f.txt").exists() && !lock.exists());
}

/// Held while it works, not only looked at: an `rm` first on PATH stops it halfway.
#[test]
fn apply_during_a_destroy_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let fx = Fx::new();
    assert!(fx.run("apply", "other").status.success());

    let d = fx.dir.path().display();
    let rm = fx.path("bin/rm");
    std::fs::create_dir(fx.path("bin")).unwrap();
    let shim = format!(
        "#!/bin/sh\ntouch '{d}/started'\nwhile [ -e '{d}/started' ] && [ ! -e '{d}/go' ]; do sleep 0.05; done\nPATH=\"${{PATH#*:}}\"\nexec rm \"$@\"\n"
    );
    std::fs::write(&rm, shim).unwrap();
    std::fs::set_permissions(&rm, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut destroy = fx
        .forjar("destroy", "other")
        .env(
            "PATH",
            format!("{d}/bin:{}", std::env::var("PATH").unwrap()),
        )
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for(&fx.path("started"), &mut destroy);

    let out = fx.run("apply", "other");
    let held = format!("locked by PID {}", destroy.id());
    assert_eq!(out.status.code(), Some(1), "apply ran: {}", text(&out));
    assert!(text(&out).contains(&held), "no owner: {}", text(&out));
    fx.release();
    assert!(destroy.wait().unwrap().success());
}

/// Runs a command that takes no `-m`.
fn words(fx: &Fx, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_forjar"));
    c.args(args).arg("--state-dir").arg(fx.path("state"));
    c.stdin(Stdio::null()).output().unwrap()
}

/// `undo`, `rollback --generation` and `snapshot restore` replace the whole
/// state dir, and used to delete the lock of the running apply with it.
#[test]
fn a_restore_during_an_apply_is_refused_and_leaves_its_lock() {
    let fx = Fx::new();
    for _ in 0..2 {
        assert!(fx.run("apply", "other").status.success());
    }
    assert!(words(&fx, &["snapshot", "save", "s"]).status.success());
    let mut apply = fx.apply_in_progress();
    let lock = fx.path("state/slow/.forjar.lock");
    let before = std::fs::read_to_string(&lock).unwrap();
    for out in [
        fx.run("undo", "slow"),
        fx.run("undo", "other"),
        words(&fx, &["rollback", "--yes", "--generation", "0"]),
        words(&fx, &["snapshot", "restore", "s", "--yes"]),
    ] {
        let held = format!("locked by PID {}", apply.id());
        assert_eq!(out.status.code(), Some(1), "it ran: {}", text(&out));
        assert!(text(&out).contains(&held), "no owner: {}", text(&out));
        assert_eq!(std::fs::read_to_string(&lock).unwrap(), before);
    }
    fx.release();
    assert!(apply.wait().unwrap().success());
    assert!(fx.state().contains("  f:"), "state: {}", fx.state());
    let out = words(&fx, &["snapshot", "restore", "s", "--yes"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(fx.state().is_empty(), "the snapshot holds no slow");
}

/// `undo` empties the state dir halfway; its own lock must survive that.
#[test]
fn apply_during_the_replay_of_an_undo_is_refused() {
    let fx = Fx::new();
    fx.release();
    assert!(fx.run("apply", "slow").status.success());
    let copied = fx.path("state/generations/0/slow/.forjar.lock");
    assert!(!copied.exists(), "a generation holds a copy of the lock");
    let cfg = std::fs::read_to_string(fx.path("forjar.yaml")).unwrap();
    let cfg = cfg.replace("content: \"f\"", "content: \"g\"");
    std::fs::write(fx.path("forjar.yaml"), cfg).unwrap();
    assert!(fx.run("apply", "slow").status.success());
    std::fs::remove_file(fx.path("go")).unwrap();
    std::fs::remove_file(fx.path("started")).unwrap();
    let mut undo = fx.forjar("undo", "slow");
    let mut undo = undo
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for(&fx.path("started"), &mut undo);
    // `other` has no state here, so there is no lock of its own to meet.
    assert!(!fx.path("state/other").exists());
    for out in [fx.run("destroy", "slow"), fx.run("apply", "other")] {
        let held = format!("locked by PID {}", undo.id());
        assert_eq!(out.status.code(), Some(1), "it ran: {}", text(&out));
        assert!(text(&out).contains(&held), "no owner: {}", text(&out));
    }
    assert!(!fx.path("o.txt").exists(), "a refused apply wrote o");
    fx.release();
    assert!(undo.wait().unwrap().success());
    assert_eq!(
        std::fs::read_to_string(fx.path("f.txt")).unwrap().trim(),
        "f"
    );
}

/// A command that rewrites state saves the copy it read, so beside an `apply`
/// it would undo what that recorded. Readers and previews are not refused.
#[test]
fn a_state_writer_during_an_apply_is_refused() {
    let fx = Fx::new();
    let mut apply = fx.apply_in_progress();
    let cfg = fx.path("forjar.yaml").display().to_string();
    let state = fx.path("state").display().to_string();
    let held = format!("locked by PID {}", apply.id());
    let writers = format!(
        "lock -f {cfg}|lock --restamp|lock-prune --yes -f {cfg}|lock-compact --yes|\
         lock-gc --yes -f {cfg}|lock-compact-all --yes|lock-sign --key k|\
         lock-rotate-keys --old-key a --new-key b|lock-defrag|lock-normalize|lock-repair|\
         lock-rehash|lock-restore|lock-tag --name a --value b|lock-migrate --from-version 1|\
         reseal --all|state-mv f g|state-rm f --force|state-encrypt|state-decrypt|\
         state-rekey|apply --refresh-only -f {cfg}"
    );
    for line in writers.split('|') {
        let out = words(&fx, &line.split_whitespace().collect::<Vec<_>>());
        assert_eq!(out.status.code(), Some(1), "{line} ran: {}", text(&out));
        assert!(text(&out).contains(&held), "{line}: {}", text(&out));
    }
    for verb in ["lock-merge X X", "lock-rebase X -f Y"] {
        let line = verb.replace('X', &state).replace('Y', &cfg);
        let mut c = Command::new(env!("CARGO_BIN_EXE_forjar"));
        c.args(line.split_whitespace()).arg("--output").arg(&state);
        let out = c.stdin(Stdio::null()).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{line} ran: {}", text(&out));
        assert!(text(&out).contains(&held), "{line}: {}", text(&out));
    }
    for line in [
        "lock-info",
        "state-list",
        "reseal --all --dry-run",
        "lock-compact",
    ] {
        let out = words(&fx, &line.split_whitespace().collect::<Vec<_>>());
        assert!(!text(&out).contains("locked by"), "{line}: {}", text(&out));
    }
    fx.release();
    assert!(apply.wait().unwrap().success());
    assert!(fx.state().contains("  t:"), "state: {}", fx.state());
}

/// Six real applies meet the same stale lock: one works, five are refused.
#[test]
fn of_six_applies_on_a_stale_lock_one_runs() {
    let fx = Fx::new();
    std::fs::create_dir_all(fx.path("state/slow")).unwrap();
    let stale = "id: gone\npid: 999999999\n";
    std::fs::write(fx.path("state/slow/.forjar.lock"), stale).unwrap();
    let mut all: Vec<Child> = (0..6)
        .map(|_| {
            fx.forjar("apply", "slow")
                .stderr(Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    let end = Instant::now() + Duration::from_secs(60);
    let mut refused = 0;
    while refused < 5 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
        let ended = |c: &mut Child| c.try_wait().unwrap().map(|s| s.success());
        let done: Vec<bool> = all.iter_mut().filter_map(ended).collect();
        assert!(!done.contains(&true), "one ended while the task waits");
        refused = done.len();
    }
    assert_eq!(refused, 5);
    fx.release();
    let won = all.iter_mut().map(|c| c.wait().unwrap().success());
    assert_eq!(won.filter(|ok| *ok).count(), 1);
}

/// The folder is not always the one of `--state-dir`, and not always there. The
/// holder is this process: it writes the root lock by hand.
#[test]
fn a_state_writer_holds_the_folder_it_writes_to() {
    let fx = Fx::new();
    fx.release();
    assert!(fx.run("apply", "slow").status.success());
    let run = |line: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_forjar"));
        c.current_dir(fx.dir.path()).args(line.split_whitespace());
        c.stdin(Stdio::null()).output().unwrap()
    };
    // `apply` of any machine and `reseal --file` in a folder held as a whole.
    std::fs::rename(fx.path("state"), fx.path("else")).unwrap();
    let root = fx.path("else/.forjar.lock");
    std::fs::write(&root, format!("id: x\npid: {}\n", std::process::id())).unwrap();
    let held = format!("locked by PID {}", std::process::id());
    for line in [
        "reseal --file else/slow/state.lock.yaml",
        "state-decrypt --state-dir else",
        "apply --yes -m other --state-dir else",
        "destroy --yes -m other --state-dir else",
    ] {
        let out = run(line);
        assert_eq!(out.status.code(), Some(1), "{line} ran: {}", text(&out));
        assert!(text(&out).contains(&held), "{line}: {}", text(&out));
    }
    std::fs::remove_file(&root).unwrap();
    let out = run("reseal --file else/slow/state.lock.yaml");
    assert!(out.status.success(), "{}", text(&out));
    let left = std::fs::read_dir(fx.path("else/slow")).unwrap().flatten();
    assert!(!left.map(|e| e.file_name()).any(|n| n == ".forjar.lock"));
    // No folder: `lock` makes one, `lock-sign` does not.
    run("lock-sign --key k --state-dir none");
    assert!(!fx.path("none").exists());
    assert!(run("lock --state-dir made").status.success());
    assert!(
        fx.path("made/slow/state.lock.yaml").exists() && !fx.path("made/.forjar.lock").exists()
    );
}

/// `apply --encrypt-state` encrypts every machine, also one that another
/// `apply` writes to now.
#[test]
fn encrypt_state_leaves_the_state_of_a_running_apply_alone() {
    let fx = Fx::new();
    let mut apply = fx.apply_in_progress();
    let encrypting = || {
        let mut c = fx.forjar("apply", "other");
        c.arg("--encrypt-state").env("FORJAR_AGE_KEY", "k");
        c.output().unwrap()
    };
    let out = encrypting();
    assert!(out.status.success(), "{}", text(&out));
    let held = format!(
        "state encryption failed: state directory is locked by PID {}",
        apply.id()
    );
    assert!(text(&out).contains(&held), "no owner: {}", text(&out));
    fx.release();
    assert!(apply.wait().unwrap().success());
    assert!(fx.state().contains("  f:"), "state: {}", fx.state());
    assert!(!text(&encrypting()).contains("locked by"));
}
