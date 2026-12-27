//! `forjar surface` says what a command may do. Here the binary has to keep to it (#1560).

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn forjar(dir: &Path, args: &str) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_forjar"));
    cmd.args(args.split_whitespace()).current_dir(dir);
    cmd.env("HOME", dir).env("TMPDIR", dir).stdin(Stdio::null());
    cmd.output().expect("forjar must run")
}

/// Every path under `dir`, with the bytes of the files.
fn tree(dir: &Path, into: &mut BTreeMap<String, Vec<u8>>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let bytes = std::fs::read(&path).unwrap_or_default();
        into.insert(path.display().to_string(), bytes);
        if path.is_dir() {
            tree(&path, into);
        }
    }
}

/// What a command needs to get past its argument check.
fn arguments(command: &str) -> &'static str {
    match command {
        "compare" | "stack-diff" => "forjar.yaml two.yaml",
        "config-merge" => "forjar.yaml two.yaml --allow-collisions",
        "diff" | "lock-diff" => "state state",
        "explain" => "a",
        "codegen" | "impact" => "-r a",
        "completion" => "bash",
        "facts" => "local",
        "find" => "--root . two",
        "multi-apply" | "parallel-apply" | "saga" | "stack-graph" => "-f forjar.yaml",
        "state-reconstruct" => "--machine local --at 2027-01-01T00:00:00Z",
        "template" => "two.yaml",
        "verb schema" => "lint",
        _ => "",
    }
}

#[test]
fn a_read_command_changes_no_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let file = dir.join("out.txt");
    let config = format!(
        "version: \"1.0\"\nname: fx\nmachines:\n  local: {{hostname: localhost, addr: 127.0.0.1}}\n\
         resources:\n  a: {{type: file, machine: local, path: {}, content: x}}\n",
        file.display()
    );
    std::fs::write(dir.join("forjar.yaml"), &config).unwrap();
    std::fs::write(dir.join("two.yaml"), &config).unwrap();
    assert!(forjar(dir, "apply --yes").status.success());
    assert!(file.exists(), "the fixture applied nothing");

    let out = forjar(dir, "surface --format json").stdout;
    let doc: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let (mut before, mut worked) = (BTreeMap::new(), 0);
    tree(dir, &mut before);
    for row in doc["commands"].as_array().unwrap() {
        let command = row["command"].as_str().unwrap();
        if row["intent"] != "read" {
            continue;
        }
        let run = forjar(dir, &format!("{command} {}", arguments(command)));
        let mut after = BTreeMap::new();
        tree(dir, &mut after);
        assert!(
            before == after,
            "`{command}` is declared `read` and changed a file"
        );
        worked += usize::from(run.status.success());
    }
    assert!(
        worked >= 80,
        "only {worked} read commands got as far as success"
    );
}

#[test]
fn host_is_the_default_noun() {
    let tmp = tempfile::tempdir().unwrap();
    let plain = forjar(tmp.path(), "surface");
    let host = forjar(tmp.path(), "host surface");
    assert!(plain.status.success() && !plain.stdout.is_empty());
    assert_eq!(host.stdout, plain.stdout);
    // What follows the noun is still kept out of an error message.
    let leak = forjar(tmp.path(), "host secrets encrypt hunter2");
    assert!(!leak.status.success());
    assert!(!String::from_utf8_lossy(&leak.stderr).contains("hunter2"));
}
