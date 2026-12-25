//! A signal ends the reaper pass: nothing is deleted after it, no heartbeat is written.

use super::execution::{mk_target, reaper_command, script_for, settle_exec, wait_until_inside};
use super::*;
use nix::sys::signal::{kill, Signal};
use nix::unistd::Pid;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Run a pass with a stub for `tool` first on PATH. When the sh test `when` holds for the
/// stub's arguments, it marks that it started and waits `secs` before the real `tool`
/// runs, and `signal` then goes to the shell alone. Returns the exit code and the log.
fn signalled(
    tmp: &Path,
    signal: Signal,
    tool: &str,
    when: &str,
    secs: u8,
) -> (Option<i32>, String) {
    let script = tmp.join("reaper.sh");
    let root = tmp.join("src");
    let rule = script_for(&root.to_string_lossy(), ReclaimKind::CargoTarget);
    std::fs::write(&script, rule).unwrap();

    let sys_path = std::env::var("PATH").unwrap();
    let bin = tmp.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let stub = bin.join(tool);
    let started = tmp.join("started");
    let mark = started.display();
    let body = format!(
        "#!/bin/sh\nPATH='{sys_path}'\nif {when}; then touch '{mark}'; sleep {secs}; fi\nexec {tool} \"$@\"\n"
    );
    std::fs::write(&stub, body).unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    settle_exec(&stub);

    let status = tmp.join("status.json");
    let path = format!("{}:{sys_path}", bin.display());
    let sh = reaper_command(&script, &status, &path);
    // An ignored SIGINT is inherited, and a shell cannot trap it: reset it for the pass.
    let pass = Command::new("env")
        .arg("--default-signal=INT")
        .arg(sh.get_program())
        .args(sh.get_args())
        .envs(sh.get_envs().filter_map(|(k, v)| Some((k, v?))))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    for _ in 0..1200 {
        if started.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let pid = Pid::from_raw(i32::try_from(pass.id()).unwrap());
    let sent = kill(pid, signal);
    let out = pass.wait_with_output().unwrap();
    let log = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(started.exists() && sent.is_ok(), "no {tool} began: {log}");
    assert!(!status.exists(), "a stopped pass wrote a heartbeat: {log}");
    assert!(!log.contains("complete:"), "{log}");
    (out.status.code(), log)
}

/// Signal a pass while a walk that reads `slow_arg` is running. The walk ends normally
/// 2 s later, so only the signal can stop the pass. `live` is a process's cwd and `dead`
/// is idle; the pass must leave both.
fn signalled_during(signal: Signal, slow_arg: &str) -> (Option<i32>, String) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dead = mk_target(&root, "a-dead");
    let live = mk_target(&root, "b-live");
    let mut holder = Command::new("sleep")
        .arg("60")
        .current_dir(&live)
        .spawn()
        .unwrap();
    wait_until_inside(&holder, &live);

    let slow = root.join(slow_arg);
    let slow = slow.to_string_lossy();
    let when = format!("[ \"$1\" = '{}' ]", slow.trim_end_matches('/'));
    let (code, log) = signalled(tmp.path(), signal, "find", &when, 2);
    holder.kill().unwrap();
    holder.wait().unwrap();
    assert!(live.exists(), "a tree in use was deleted: {log}");
    assert!(dead.exists(), "deleted after the signal: {log}");
    (code, log)
}

#[test]
fn sigterm_during_an_idle_check_ends_the_pass() {
    let (code, log) = signalled_during(Signal::SIGTERM, "a-dead");
    assert_eq!(code, Some(143), "{log}");
    assert!(log.contains("signal received: pass stopped"), "{log}");
}

/// The finder's stdout is redirected here; the log line must still come out.
#[test]
fn sigint_during_a_marker_walk_ends_the_pass_and_is_logged() {
    let (code, log) = signalled_during(Signal::SIGINT, "");
    assert_eq!(code, Some(130), "{log}");
    assert!(log.contains("signal received: pass stopped"), "{log}");
}

#[test]
fn sigterm_during_a_delete_ends_the_pass_after_it_is_logged() {
    let tmp = tempfile::tempdir().unwrap();
    let dead = mk_target(&tmp.path().join("src"), "a-dead");
    let dead_s = dead.to_string_lossy();
    let when = format!("[ \"$1 $3\" = '-rf {dead_s}' ]");
    let (code, log) = signalled(tmp.path(), Signal::SIGTERM, "rm", &when, 2);
    assert_eq!(code, Some(143), "{log}");
    assert!(!dead.exists(), "{log}");
    let reclaimed = |l: &str| l.contains("  reclaimed ") && l.ends_with(&*dead_s);
    assert!(log.lines().any(reclaimed), "{log}");
    assert!(log.contains("signal received: pass stopped"), "{log}");
}
