//! PMAT-2570: ten flags of `graph` and `validate` hung or overflowed the stack on resources that
//! depend on each other in a ring.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const RING: &str = r#"
version: "1.0"
name: ring
machines: {m: {hostname: m, addr: 127.0.0.1}}
resources:
  a: {type: file, machine: m, path: /tmp/a, content: x, depends_on: [c]}
  b: {type: file, machine: m, path: /tmp/b, content: x, depends_on: [a]}
  c: {type: file, machine: m, path: /tmp/c, content: x, depends_on: [b]}
"#;

fn forjar(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_forjar"));
    command.args(args).stdin(Stdio::null());
    command
}

/// Every flag of `command` that takes no value.
fn flags(command: &str) -> Vec<String> {
    let help = forjar(&[command, "--help"]).output().expect("help").stdout;
    let help = String::from_utf8_lossy(&help).into_owned();
    help.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("--") && !l.contains('<') && !l.starts_with("--help"))
        .map(|l| l.split_whitespace().next().unwrap_or(l).to_string())
        .collect()
}

/// How `command flag` ends on `config`: the exit code, or `None` after ten seconds or a signal.
fn ends(command: &str, flag: &str, config: &str) -> Option<i32> {
    let mut child = forjar(&[command, "-f", config, flag])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("forjar starts");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if let Some(status) = child.try_wait().expect("wait") {
            return status.code();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    child.kill().expect("kill");
    child.wait().expect("wait").code()
}

#[test]
fn every_flag_ends_on_a_ring() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = dir.path().join("forjar.yaml");
    std::fs::write(&file, RING).expect("config");
    let file = file.to_str().expect("utf-8");
    let mut bad = Vec::new();
    for command in ["graph", "validate"] {
        let flags = flags(command);
        assert!(flags.len() > 100, "{command}: {} flags", flags.len());
        bad.extend(
            flags
                .iter()
                .filter(|flag| ends(command, flag, file).is_none())
                .map(|flag| format!("{command} {flag}")),
        );
    }
    assert!(bad.is_empty(), "did not end by itself: {bad:?}");
}

#[test]
fn the_ring_is_named() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = dir.path().join("forjar.yaml");
    std::fs::write(&file, RING).expect("config");
    let out = forjar(&[
        "graph",
        "--longest-path",
        "-f",
        file.to_str().expect("utf-8"),
    ])
    .output()
    .expect("forjar runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(
        said.contains("dependency cycle detected involving"),
        "{said}"
    );
}
