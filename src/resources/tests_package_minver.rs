//! forjar: `version: ">=X"` on an apt package is a MINIMUM. A host below it installs the
//! candidate; at or above it runs nothing; an install that does not reach it fails loud.
//! (paiml/infra#6308: `tmux-patched` declared a fix but an installed 3.2a never upgraded,
//! because `present` only acted on a missing package.)
//!
//! Script-text assertions, plus a real `bash` run of the generated script with stub
//! `sudo`, `dpkg`, `dpkg-query` and `apt-get` on PATH, so the upgrade is observed.
//!
//! The stubs behave like the real tools: `dpkg-query -W` and `dpkg -l` exit 1 with no
//! output for a package that is not in the database, and `dpkg-query -W` with a format
//! that has no newline prints every installed architecture's version back to back.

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

fn pin_script() -> String {
    let mut r = make_apt_resource(&["tmux"]);
    r.version = Some(PIN.to_string());
    apply_script(&r)
}

fn latest_script() -> String {
    let mut r = make_apt_resource(&["tmux"]);
    r.state = Some("latest".to_string());
    apply_script(&r)
}

/// One installed record as `dpkg-query -W -f='${db:Status-Abbrev} ${Version}\n'` prints it.
fn row(version: &str) -> String {
    format!("ii {version}\n")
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

/// A stub tool tree: the stubs read the database from $STATE (one record per line, as the
/// real format prints it), and `apt-get install` writes $CANDIDATE there unless $STUCK is set.
fn sandbox(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("forjar-minver-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let stubs = [
        ("sudo", "#!/bin/sh\nexec \"$@\"\n"),
        (
            "dpkg",
            "#!/bin/sh\n\
             if [ \"$1\" = \"-l\" ]; then\n\
               grep -q '^ii ' \"$STATE\" 2>/dev/null || exit 1\n\
               echo \"ii  $2 stub\"; exit 0\n\
             fi\n\
             exec /usr/bin/dpkg \"$@\"\n",
        ),
        (
            "dpkg-query",
            "#!/bin/sh\n\
             [ -z \"${QUERY_FAIL:-}\" ] || exit 1\n\
             [ -s \"$STATE\" ] || exit 1\n\
             case \"$*\" in\n\
               *Status-Abbrev*) cat \"$STATE\" ;;\n\
               *) cut -d' ' -f2 \"$STATE\" | tr -d '\\n' ;;\n\
             esac\n",
        ),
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

/// Runs `script` against the sandbox with `installed` records on the host (empty when the
/// package is absent) and `candidate` records as what apt-get would install. `stuck` makes
/// apt-get install nothing.
fn run(name: &str, script: &str, installed: &str, candidate: &str, stuck: bool) -> Run {
    run_env(name, script, installed, candidate, stuck, &[])
}

/// `run` with extra environment for the stubs (`QUERY_FAIL` makes `dpkg-query` exit 1
/// while `dpkg -l` still reports the package installed).
fn run_env(
    name: &str,
    script: &str,
    installed: &str,
    candidate: &str,
    stuck: bool,
    env: &[(&str, &str)],
) -> Run {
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
        .arg(script)
        .env("PATH", path)
        .env("STATE", &state)
        .env("CANDIDATE", &cand)
        .env("LOG", &log);
    if stuck {
        cmd.env("STUCK", "1");
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("sh runs");
    let log = fs::read_to_string(&log).unwrap_or_default();
    Run { out, log }
}

fn installed_nothing(r: &Run) -> bool {
    !r.log.lines().any(|l| l.contains("install"))
}

fn stderr(r: &Run) -> String {
    String::from_utf8_lossy(&r.out.stderr).into_owned()
}

#[test]
fn a_host_below_the_minimum_upgrades_to_the_candidate() {
    let r = run(
        "below",
        &min_script(),
        &row("3.2a-4ubuntu0.2"),
        &row(PIN),
        false,
    );
    assert!(r.out.status.success(), "{}", stderr(&r));
    assert!(
        r.log.contains("install"),
        "apt-get install must run: {:?}",
        r.log
    );
    assert!(r.log.contains("tmux"), "{:?}", r.log);
}

#[test]
fn a_host_at_the_minimum_runs_nothing() {
    let r = run("at", &min_script(), &row(PIN), &row(PIN), false);
    assert!(r.out.status.success(), "{}", stderr(&r));
    assert!(
        installed_nothing(&r),
        "no install at the minimum: {:?}",
        r.log
    );
}

#[test]
fn a_host_above_the_minimum_is_not_downgraded() {
    let r = run(
        "above",
        &min_script(),
        &row("3.2a-4ubuntu0.4"),
        &row(PIN),
        false,
    );
    assert!(r.out.status.success(), "{}", stderr(&r));
    assert!(
        installed_nothing(&r),
        "no install above the minimum: {:?}",
        r.log
    );
}

#[test]
fn an_absent_package_with_a_minimum_installs_the_candidate_and_ends_rc_0() {
    let r = run("absent", &min_script(), "", &row(PIN), false);
    assert!(r.out.status.success(), "rc must be 0: {}", stderr(&r));
    assert!(
        r.log.contains("install"),
        "apt-get install must run: {:?}",
        r.log
    );
    assert!(r.log.contains("tmux"), "{:?}", r.log);
}

#[test]
fn an_absent_package_whose_install_does_not_reach_the_minimum_fails_loud() {
    let r = run("absent-stuck", &min_script(), "", "", true);
    assert!(!r.out.status.success(), "must fail, not converge");
    assert!(
        stderr(&r).contains("forjar: tmux"),
        "the diagnostic must name the package: {:?}",
        stderr(&r)
    );
}

#[test]
fn an_install_below_the_minimum_that_does_not_reach_it_fails_loud() {
    let r = run(
        "stuck",
        &min_script(),
        &row("3.2a-4ubuntu0.2"),
        &row("3.2a-4ubuntu0.2"),
        true,
    );
    assert!(!r.out.status.success(), "must fail, not converge");
    assert!(
        stderr(&r).contains("forjar: tmux"),
        "the diagnostic must name the package: {:?}",
        stderr(&r)
    );
}

#[test]
fn a_multi_arch_package_with_one_architecture_below_the_minimum_is_upgraded() {
    let installed = format!("{}{}", row("3.2a-4ubuntu0.2"), row("3.2a-4ubuntu0.4"));
    let r = run(
        "multiarch-below",
        &min_script(),
        &installed,
        &row(PIN),
        false,
    );
    assert!(r.out.status.success(), "{}", stderr(&r));
    assert!(
        r.log.contains("install"),
        "one arch below must install: {:?}",
        r.log
    );
}

#[test]
fn a_multi_arch_package_with_every_architecture_at_the_minimum_runs_nothing() {
    let installed = format!("{}{}", row(PIN), row(PIN));
    let r = run("multiarch-at", &min_script(), &installed, &row(PIN), false);
    assert!(r.out.status.success(), "{}", stderr(&r));
    assert!(
        installed_nothing(&r),
        "no install at the minimum: {:?}",
        r.log
    );
}

#[test]
fn an_exact_pin_whose_absent_package_does_not_install_fails_loud() {
    let r = run("pin-absent-stuck", &pin_script(), "", "", true);
    assert!(!r.out.status.success(), "must fail, not converge");
    assert!(
        stderr(&r).contains("forjar: tmux"),
        "the diagnostic must name the package: {:?}",
        stderr(&r)
    );
}

#[test]
fn a_latest_package_whose_absent_install_does_not_arrive_fails_loud() {
    let r = run("latest-absent-stuck", &latest_script(), "", "", true);
    assert!(!r.out.status.success(), "must fail, not converge");
    assert!(
        stderr(&r).contains("forjar: tmux"),
        "the diagnostic must name the package: {:?}",
        stderr(&r)
    );
}

#[test]
fn a_pin_whose_version_query_fails_after_the_install_fails_loud() {
    let r = run_env(
        "pin-query-fails",
        &pin_script(),
        &row(PIN),
        &row(PIN),
        false,
        &[("QUERY_FAIL", "1")],
    );
    assert!(!r.out.status.success(), "must fail, not converge");
    assert!(
        stderr(&r).contains("forjar: tmux"),
        "the diagnostic must name the package: {:?}",
        stderr(&r)
    );
}

// Mutants: each fixed site with its guard taken off. A mutant is detected when the
// scenario that the guard protects no longer holds its spec.

fn mutate(script: &str, from: &str, to: &str) -> String {
    assert!(script.contains(from), "mutant site not found: {from}");
    script.replace(from, to)
}

/// The pre-check `dpkg -l` already sends an absent package to the install, so the
/// "no `ii` record in the version query" guard is what a readable-but-empty query relies
/// on: `dpkg -l` says installed, the query prints nothing, and the install must still run.
#[test]
fn a_minimum_whose_version_query_is_empty_is_reinstalled_not_trusted() {
    let r = run_env(
        "query-empty",
        &min_script(),
        &row("3.2a-4ubuntu0.4"),
        &row(PIN),
        false,
        &[("QUERY_FAIL", "1")],
    );
    assert!(
        r.log.contains("install"),
        "the install must run: {:?}",
        r.log
    );
}

#[test]
fn mutant_no_empty_query_check_on_the_minimum_is_detected() {
    let m = mutate(
        &min_script(),
        "if [ \"$installed\" = \"0\" ] || [ \"$ok\" = \"0\" ]; then NEED_INSTALL=1; fi",
        "if [ \"$ok\" = \"0\" ]; then NEED_INSTALL=1; fi",
    );
    let r = run_env(
        "m-empty-query",
        &m,
        &row("3.2a-4ubuntu0.4"),
        &row(PIN),
        false,
        &[("QUERY_FAIL", "1")],
    );
    assert!(
        !r.log.contains("install"),
        "the query-empty test must catch this mutant (it installs nothing): {:?}",
        r.log
    );
}

#[test]
fn mutant_no_minimum_check_after_install_is_detected() {
    let m = mutate(
        &min_script(),
        "if [ \"$installed\" = \"0\" ] || [ \"$ok\" = \"0\" ]; then echo",
        "if [ \"$installed\" = \"0\" ]; then echo",
    );
    let r = run(
        "m-post-min",
        &m,
        &row("3.2a-4ubuntu0.2"),
        &row("3.2a-4ubuntu0.2"),
        true,
    );
    assert!(
        (r.out.status.success() || !stderr(&r).contains("forjar: tmux")),
        "the stuck-install test must catch this mutant: {:?}",
        stderr(&r)
    );
}

#[test]
fn mutant_pin_query_without_guard_is_detected() {
    let m = mutate(
        &pin_script(),
        "dpkg-query -W -f='${Version}' \"$pkg\" 2>/dev/null || true)\"",
        "dpkg-query -W -f='${Version}' \"$pkg\" 2>/dev/null)\"",
    );
    let r = run_env(
        "m-pin-query",
        &m,
        &row(PIN),
        &row(PIN),
        false,
        &[("QUERY_FAIL", "1")],
    );
    assert!(
        (r.out.status.success() || !stderr(&r).contains("forjar: tmux")),
        "the query-failure test must catch this mutant: {:?}",
        stderr(&r)
    );
}

#[test]
fn mutant_postcondition_without_named_diagnostic_is_detected() {
    let from = "if ! dpkg -l \"$pkg\" 2>/dev/null | grep -q '^ii '; then echo \"forjar: $pkg is not installed\" >&2; exit 1; fi";
    let to = "dpkg -l \"$pkg\" 2>/dev/null | grep -q '^ii '";
    for (name, script) in [
        ("m-post-present", min_script()),
        ("m-post-latest", latest_script()),
    ] {
        let m = mutate(&script, from, to);
        let r = run(name, &m, "", "", true);
        assert!(
            (r.out.status.success() || !stderr(&r).contains("forjar: tmux")),
            "{name}: the absent-install test must catch this mutant: {:?}",
            stderr(&r)
        );
    }
}

#[test]
fn mutant_single_line_version_query_is_detected() {
    let m = mutate(
        &min_script(),
        "${db:Status-Abbrev} ${Version}\\n",
        "${Version}\\n",
    );
    let r = run(
        "m-multiarch",
        &m,
        &format!("{}{}", row("3.2a-4ubuntu0.2"), row("3.2a-4ubuntu0.4")),
        &row(PIN),
        false,
    );
    assert!(
        !(r.out.status.success() && r.log.contains("install")),
        "the multi-arch test must catch this mutant: {:?}",
        r.log
    );
}

#[test]
fn the_generated_apt_scripts_survive_the_bashrs_gate() {
    let mut absent = make_apt_resource(&["tmux"]);
    absent.state = Some("absent".to_string());
    for script in [
        min_script(),
        pin_script(),
        latest_script(),
        apply_script(&absent),
    ] {
        crate::core::purifier::validate_script(&script)
            .unwrap_or_else(|e| panic!("bashrs refused a generated apt script: {e}\n{script}"));
    }
}
