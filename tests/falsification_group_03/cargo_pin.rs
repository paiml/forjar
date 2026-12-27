//! `forjar check` holds a cargo package to its pinned version, not to a substring of it (#2510).
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Does `forjar check` pass for this pin, when the binary prints `live`?
fn passes(pin: &str, live: &str) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let list = "[ \"$1\" = install ] && printf 'tool v9.9.9:\\n    tool\\n'";
    script(&bin.join("cargo"), list);
    script(&bin.join("tool"), &format!("echo '{live}'"));
    let config = format!(
        "version: \"1.0\"\nname: fx\nmachines:\n  m: {{hostname: localhost, addr: 127.0.0.1}}\n\
         resources:\n  t: {{type: package, machine: m, provider: cargo, packages: [tool], \
         version: \"{pin}\"}}\n"
    );
    std::fs::write(dir.path().join("forjar.yaml"), config).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_forjar"));
    cmd.arg("check")
        .current_dir(dir.path())
        .stdin(Stdio::null());
    cmd.env("PATH", path).env("CARGO_HOME", dir.path());
    let out = cmd.output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("t (m)"), "the check did not run: {text}");
    out.status.success()
}

#[test]
fn only_the_pinned_version_passes() {
    for live in [
        "tool 1.2.3",
        "tool v1.2.3 (abc 2026-01-01)",
        "1.2.3",
        "tool-1.2.3",
    ] {
        assert!(passes("1.2.3", live), "{live}");
    }
    for live in ["tool 1.2.30", "tool 11.2.3", "tool 0.1.2.3", "tool 1.2.4"] {
        assert!(!passes("1.2.3", live), "{live}");
    }
    assert!(
        passes("0.1", "tool 0.1.5"),
        "a partial pin admits its patches"
    );
    assert!(!passes("0.1", "tool 0.15.0"));
}
