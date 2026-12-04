//! forjar: `version: ">=X"` on an apt package is a MINIMUM. A host below it installs the
//! candidate; at or above it runs nothing; an install that does not reach it fails loud.
//! (paiml/infra#6308: `tmux-patched` declared a fix but an installed 3.2a never upgraded,
//! because `present` only acted on a missing package.)
//!
//! Script-text assertions, plus a real `bash` run of the generated script with stub
//! `sudo`, `dpkg`, `dpkg-query` and `apt-get` on PATH, so the upgrade is observed.

use super::package::*;
use super::tests_package::make_apt_resource;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const MIN: &str = ">=3.2a-4ubuntu0.3";
const PIN: &str = "3.2a-4ubuntu0.3";

fn min_script() -> String {
    let mut r = make_apt_resource(&["tmux"]);
    r.version = Some(MIN.to_string());
    apply_script(&r)
}

#[test]
fn a_minimum_version_is_not_passed_to_apt_as_a_pin() {
    let s = min_script();
    assert!(!s.contains("'tmux="), "no exact pin: {s}");
    assert!(
        !s.contains(">="),
        "the constraint must not reach apt-get: {s}"
    );
}

#[test]
fn a_minimum_version_compares_the_installed_version_with_dpkg() {
    let s = min_script();
    assert!(s.contains("dpkg --compare-versions"), "{s}");
    assert!(s.contains(&format!("'{PIN}'")), "{s}");
}

/// A stub tool tree: the stubs read the installed version from $STATE, and `apt-get
/// install` writes $CANDIDATE there unless $STUCK is set.
fn sandbox(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("forjar-minver-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let stubs = [
        ("sudo", "#!/bin/sh\nexec \"$@\"\n"),
        (
            "dpkg",
            "#!/bin/sh\nif [ \"$1\" = \"-l\" ]; then echo \"ii  $2 stub\"; exit 0; fi\nexec /usr/bin/dpkg \"$@\"\n",
        ),
        ("dpkg-query", "#!/bin/sh\ncat \"$STATE\"\n"),
        (
            "apt-get",
            "#!/bin/sh\necho \"$*\" >> \"$LOG\"\nif [ -z \"${STUCK:-}\" ]; then cat \"$CANDIDATE\" > \"$STATE\"; fi\nexit 0\n",
        ),
    ];
    for (file, body) in stubs {
        let p = bin.join(file);
        fs::write(&p, body).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    dir
}

struct Run {
    out: Output,
    log: String,
}

/// Runs the minimum-version script against the sandbox with `installed` on the host and
/// `candidate` as what apt-get would install. `stuck` makes apt-get install nothing.
fn run(name: &str, installed: &str, candidate: &str, stuck: bool) -> Run {
    let dir = sandbox(name);
    let state = dir.join("state");
    let cand = dir.join("candidate");
    let log = dir.join("apt.log");
    fs::write(&state, installed).unwrap();
    fs::write(&cand, candidate).unwrap();
    let path = format!(
        "{}:{}",
        dir.join("bin").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut cmd = Command::new("bash");
    cmd.arg("-c")
        .arg(min_script())
        .env("PATH", path)
        .env("STATE", &state)
        .env("CANDIDATE", &cand)
        .env("LOG", &log);
    if stuck {
        cmd.env("STUCK", "1");
    }
    let out = cmd.output().expect("sh runs");
    let log = fs::read_to_string(&log).unwrap_or_default();
    Run { out, log }
}

fn installed_nothing(r: &Run) -> bool {
    !r.log.lines().any(|l| l.contains("install"))
}

#[test]
fn a_host_below_the_minimum_upgrades_to_the_candidate() {
    let r = run("below", "3.2a-4ubuntu0.2", PIN, false);
    assert!(
        r.out.status.success(),
        "{}",
        String::from_utf8_lossy(&r.out.stderr)
    );
    assert!(
        r.log.contains("install"),
        "apt-get install must run: {:?}",
        r.log
    );
    assert!(r.log.contains("tmux"), "{:?}", r.log);
}

#[test]
fn a_host_at_the_minimum_runs_nothing() {
    let r = run("at", PIN, PIN, false);
    assert!(
        r.out.status.success(),
        "{}",
        String::from_utf8_lossy(&r.out.stderr)
    );
    assert!(
        installed_nothing(&r),
        "no install at the minimum: {:?}",
        r.log
    );
}

#[test]
fn a_host_above_the_minimum_is_not_downgraded() {
    let r = run("above", "3.2a-4ubuntu0.4", PIN, false);
    assert!(
        r.out.status.success(),
        "{}",
        String::from_utf8_lossy(&r.out.stderr)
    );
    assert!(
        installed_nothing(&r),
        "no install above the minimum: {:?}",
        r.log
    );
}

#[test]
fn an_install_that_does_not_reach_the_minimum_fails_loud() {
    let r = run("stuck", "3.2a-4ubuntu0.2", "3.2a-4ubuntu0.2", true);
    assert!(!r.out.status.success(), "must fail, not converge");
}
