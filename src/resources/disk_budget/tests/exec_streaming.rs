//! FS-1882ER: the cargo walk streams and is time-bounded, the TERM/INT trap stops the
//! pass at once, and a glob root is expanded by the finder.

use super::execution::{mk_target, run_env, script_for};
use super::*;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;

/// Only a walk of `root` is slowed: every other `find` (the /proc scan) runs for real.
fn walk_only(root: &std::path::Path, body: &str) -> String {
    format!(
        "case \"$1\" in '{}')\n{body}\n;;\n*) exec /usr/bin/find \"$@\" ;;\nesac",
        root.display()
    )
}

fn shim(dir: &std::path::Path, tool: &str, body: &str) -> std::path::PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join(tool);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir.to_path_buf()
}

/// A find that prints one real marker, then outlives its per-walk timeout. The
/// marker it printed is an idle, provably dead target: it must be reclaimed, and
/// the pass must say it did not finish. `exec` so the timeout kills the walk itself.
#[test]
fn a_timed_out_cargo_walk_keeps_the_candidates_it_found_and_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dead = mk_target(&root, "dead");
    let script = tmp.path().join("reaper.sh");
    std::fs::write(
        &script,
        script_for(&root.to_string_lossy(), ReclaimKind::CargoTarget),
    )
    .unwrap();
    let marker = dead.join(".rustc_info.json");
    let body = format!("echo '{}'\nexec sleep 30", marker.display());
    let slow = shim(&tmp.path().join("slow"), "find", &walk_only(&root, &body));
    let path = format!("{}:{}", slow.display(), std::env::var("PATH").unwrap());
    let started = std::time::Instant::now();
    let env = [("FORJAR_BUDGET_FIND_TIMEOUT", "2")];
    let status = tmp.path().join("status.json");
    let log = run_env(&script, &status, &path, &env);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(15),
        "the walk must end at its timeout: {log}"
    );
    assert!(log.contains("timed out"), "{log}");
    assert!(log.contains("examined 1,"), "{log}");
    assert!(
        !dead.exists(),
        "the candidate found before the timeout is idle and must be reclaimed: {log}"
    );
    assert!(
        log.contains("FAILED") && log.contains("NOT MEASURED"),
        "a timed-out pass must not report complete: {log}"
    );
}

/// SIGTERM stops the pass at once: exit 143, no heartbeat written, the reason named.
#[test]
fn sigterm_stops_the_pass_at_once_and_writes_no_heartbeat() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let _dead = mk_target(&root, "dead");
    let script = tmp.path().join("reaper.sh");
    std::fs::write(
        &script,
        script_for(&root.to_string_lossy(), ReclaimKind::CargoTarget),
    )
    .unwrap();
    let started_file = tmp.path().join("find-started");
    let body = format!("touch '{}'\nexec sleep 20", started_file.display());
    let slow = shim(&tmp.path().join("slow"), "find", &walk_only(&root, &body));
    let dfdir = tmp.path().join("dfstub");
    std::fs::create_dir_all(&dfdir).unwrap();
    let df = dfdir.join("df");
    std::fs::write(
        &df,
        "#!/bin/sh\necho 'Filesystem 1024-blocks Used Available Capacity Mounted on'\necho '/dev/stub 4 1 1 81% /'\n",
    )
    .unwrap();
    std::fs::set_permissions(&df, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}:{}",
        slow.display(),
        dfdir.display(),
        std::env::var("PATH").unwrap()
    );
    let status = tmp.path().join("status.json");
    let child = std::process::Command::new("sh")
        .arg(&script)
        .env("PATH", &path)
        .env("FORJAR_BUDGET_EXECUTE", "1")
        .env("FORJAR_BUDGET_STATUS", &status)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        // Own process group: the TERM reaches the walk too, as a terminal or systemd would.
        .process_group(0)
        .spawn()
        .expect("spawn reaper");
    let pid = child.id();
    for _ in 0..400 {
        if started_file.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(started_file.exists(), "the walk never started");
    let t0 = std::time::Instant::now();
    let killed = std::process::Command::new("kill")
        .args(["-TERM", "--", &format!("-{pid}")])
        .status()
        .unwrap();
    assert!(killed.success());
    let out = child.wait_with_output().unwrap();
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        t0.elapsed() < std::time::Duration::from_secs(10),
        "SIGTERM must stop the pass at once, not run on: {log}"
    );
    assert_eq!(out.status.code(), Some(143), "{log}");
    assert!(log.contains("signal"), "the reason must be named: {log}");
    assert!(
        !status.exists(),
        "a stopped pass must not write a heartbeat"
    );
}

/// A glob root is expanded by the cargo finder: each matching directory is walked.
#[test]
fn a_glob_root_reaches_every_matching_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let a = mk_target(&tmp.path().join("w-a"), "target");
    let b = mk_target(&tmp.path().join("w-b"), "target");
    let other = mk_target(&tmp.path().join("keep-x"), "target");
    let glob_root = format!("{}/w-*", tmp.path().display());
    let script = tmp.path().join("reaper.sh");
    std::fs::write(&script, script_for(&glob_root, ReclaimKind::CargoTarget)).unwrap();
    let status = tmp.path().join("status.json");
    let path = std::env::var("PATH").unwrap();
    let log = run_env(&script, &status, &path, &[]);
    assert!(!a.exists(), "w-a/target must be reclaimed: {log}");
    assert!(!b.exists(), "w-b/target must be reclaimed: {log}");
    assert!(
        other.exists(),
        "a directory outside the glob must be kept: {log}"
    );
}
