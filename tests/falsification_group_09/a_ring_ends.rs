//! PMAT-2570: twelve flags of `graph` and `validate` hung or overflowed the stack on resources that
//! depend on each other in a ring.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A config where each `name: dependencies` is a file.
fn config(resources: &[(&str, &str)]) -> String {
    let mut text = String::from(
        "version: \"1.0\"\nname: ring\nmachines: {m: {hostname: m, addr: 127.0.0.1}}\nresources:\n",
    );
    for (name, on) in resources {
        text += &format!(
            "  {name}: {{type: file, machine: m, path: /tmp/{name}, content: x, depends_on: [{on}]}}\n"
        );
    }
    text
}

fn forjar(args: &[&str], dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_forjar"));
    command.args(args).current_dir(dir).stdin(Stdio::null());
    command
}

/// Every flag of `command` that takes no value.
fn flags(command: &str) -> Vec<String> {
    let help = forjar(&[command, "--help"], Path::new("."))
        .output()
        .expect("help")
        .stdout;
    let help = String::from_utf8_lossy(&help).into_owned();
    help.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("--") && !l.contains('<') && !l.starts_with("--help"))
        .map(|l| l.split_whitespace().next().unwrap_or(l).to_string())
        .collect()
}

/// Whether `command flag` ends by itself within ten seconds.
fn ends(command: &str, flag: &str, dir: &Path) -> bool {
    let mut child = forjar(&[command, "-f", "forjar.yaml", flag], dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("forjar starts");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if let Some(status) = child.try_wait().expect("wait") {
            return status.code().is_some();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    child.kill().expect("kill");
    child.wait().expect("wait");
    false
}

/// The flags that do not end on these resources.
fn endless(resources: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().expect("a folder");
    std::fs::write(dir.path().join("forjar.yaml"), config(resources)).expect("config");
    let mut bad = Vec::new();
    for command in ["graph", "validate"] {
        let flags = flags(command);
        assert!(flags.len() > 100, "{command}: {} flags", flags.len());
        bad.extend(
            flags
                .iter()
                .filter(|flag| !ends(command, flag, dir.path()))
                .map(|flag| format!("{command} {flag}")),
        );
    }
    bad
}

#[test]
fn every_flag_ends_on_a_ring() {
    assert_eq!(endless(&[("a", "c"), ("b", "a"), ("c", "b")]), [""; 0]);
}

/// `t` and `r` are outside: one member depends on `t`, and `r` on one member.
#[test]
fn every_flag_ends_on_a_ring_with_others() {
    let ring = [("a", "c, t"), ("b", "a"), ("c", "b"), ("t", ""), ("r", "a")];
    assert_eq!(endless(&ring), [""; 0]);
}

#[test]
fn the_ring_is_named() {
    let dir = tempfile::tempdir().expect("a folder");
    std::fs::write(
        dir.path().join("forjar.yaml"),
        config(&[("a", "b"), ("b", "a")]),
    )
    .expect("config");
    let out = forjar(
        &["graph", "--longest-path", "-f", "forjar.yaml"],
        dir.path(),
    )
    .output()
    .expect("forjar runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(
        said.contains("dependency cycle detected involving"),
        "{said}"
    );
}

/// A dependency from an included file is not in the file that is read.
#[test]
fn a_dependency_from_an_include_is_no_ring() {
    let dir = tempfile::tempdir().expect("a folder");
    let main = format!("includes: [inc.yaml]\n{}", config(&[("a", "base")]));
    std::fs::write(dir.path().join("forjar.yaml"), main).expect("config");
    std::fs::write(dir.path().join("inc.yaml"), config(&[("base", "")])).expect("include");
    let out = forjar(
        &["graph", "--dependency-depth", "-f", "forjar.yaml"],
        dir.path(),
    )
    .output()
    .expect("forjar runs");
    assert!(out.status.success(), "{out:?}");
}
