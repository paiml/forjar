//! forjar: `version: ">=X"` on an apt package is a MINIMUM. A host below it installs the
//! candidate; at or above it runs nothing; an install that does not reach it fails loud.
//! (paiml/infra#6308: `tmux-patched` declared a fix but an installed 3.2a never upgraded,
//! because `present` only acted on a missing package.)
//!
//! Script-text assertions, plus a real `bash` run of the generated script with stub
//! `sudo`, `dpkg`, `dpkg-query` and `apt-get` on PATH, so the upgrade is observed.
//!
//! The stubs render what the real tools would print. `dpkg-query -W -f=FORMAT` substitutes
//! `${db:Status-Abbrev}` and `${Version}` into FORMAT for each installed record and prints
//! `\n` as a newline; a format with no `\n` prints the records back to back. `dpkg-query`
//! and `dpkg -l` exit 1 with a diagnostic and no stdout for a package not in the database.
//! A field the stub does not know is refused with a non-zero exit (the real tool prints it
//! empty and exits 0; the stub is stricter on purpose, so a new field cannot pass silently).

use super::package::*;
use super::tests_package::make_apt_resource;
use std::fs;
use std::path::{Path, PathBuf};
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

/// The stub programs `sandbox` writes into its bin directory: (file name, script body).
const STUBS: &[(&str, &str)] = &[
    ("sudo", "#!/bin/sh\nexec \"$@\"\n"),
    (
        "dpkg",
        r##"#!/bin/bash
if [ "$1" = "-l" ]; then
  if ! grep -q '^ii ' "$STATE" 2>/dev/null; then
    echo "dpkg-query: no packages found matching $2" >&2; exit 1
  fi
  while read -r st v; do
    if [ "$st" = "ii" ]; then echo "ii  $2 $v"; fi
    [ -z "${SLOW:-}" ] || sleep "$SLOW"
  done < "$STATE"
  exit 0
fi
exec /usr/bin/dpkg "$@"
"##,
    ),
    (
        "dpkg-query",
        r##"#!/bin/bash
[ -z "${QUERY_FAIL:-}" ] || exit 1
fmt=""; pkg=""
for a in "$@"; do
  case "$a" in
    -W|--show) ;;
    -f=*) fmt="${a#-f=}" ;;
    -*) echo "dpkg-query stub: unknown option $a" >&2; exit 2 ;;
    *) pkg="$a" ;;
  esac
done
t="$fmt"; t="${t//\$\{db:Status-Abbrev\}/}"; t="${t//\$\{Version\}/}"
case "$t" in *'${'*) echo "dpkg-query stub: unknown field in format: $fmt" >&2; exit 2 ;; esac
if [ ! -s "$STATE" ]; then echo "dpkg-query: no packages found matching $pkg" >&2; exit 1; fi
while read -r st v; do
  r="$fmt"
  r="${r//\$\{db:Status-Abbrev\}/$st }"
  r="${r//\$\{Version\}/$v}"
  r="${r//\\n/$'\n'}"
  printf '%s' "$r"
done < "$STATE"
"##,
    ),
    (
        "apt-get",
        r##"#!/bin/bash
echo "$*" >> "$LOG"
case " $* " in
  *" install "*) ;;
  *) exit 0 ;;
esac
if [ ! -s "$CANDIDATE" ]; then echo "E: Unable to locate package" >&2; exit 100; fi
if [ -z "${STUCK:-}" ]; then cat "$CANDIDATE" > "$STATE"; fi
exit 0
"##,
    ),
];

/// Writes an executable file from a child process. If this process wrote it, a test thread
/// that forks at that moment would pass the open write handle to its own child, and running
/// the file would fail with "Text file busy". `sh` then falls through to the real program of
/// the same name on PATH, which here is the real `apt-get`.
fn write_program(path: &Path, body: &str) {
    let done = Command::new("sh")
        .args([
            "-c",
            r#"printf '%s' "$1" > "$2" && chmod 755 "$2""#,
            "sh",
            body,
        ])
        .arg(path)
        .status()
        .expect("sh runs");
    assert!(done.success(), "write {}", path.display());
}

/// A stub tool tree: the stubs read the database from $STATE (one record per line, as the
/// real format prints it), and `apt-get install` writes $CANDIDATE there unless $STUCK is set.
fn sandbox(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("forjar-minver-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    for (file, body) in STUBS {
        let p = bin.join(file);
        write_program(&p, body);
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

/// Runs the `dpkg-query` stub directly with `args` against `installed` records.
fn query_stub(name: &str, installed: &str, args: &[&str]) -> (bool, String, String) {
    let dir = sandbox(name);
    let state = dir.join("state");
    fs::write(&state, installed).unwrap();
    let out = Command::new(dir.join("bin").join("dpkg-query"))
        .args(args)
        .env("STATE", &state)
        .env_remove("QUERY_FAIL")
        .output()
        .expect("stub runs");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Real `dpkg-query -W -f='${db:Status-Abbrev} ${Version}\n' libc6` on a multi-arch host
/// prints one line per architecture; the stub renders the same lines.
#[test]
fn the_dpkg_query_stub_renders_a_newline_format_one_line_per_record() {
    let installed = format!("{}{}", row("3.2a-4ubuntu0.2"), row("3.2a-4ubuntu0.4"));
    let (ok, out, _) = query_stub(
        "render-nl",
        &installed,
        &["-W", "-f=${db:Status-Abbrev} ${Version}\\n", "tmux"],
    );
    assert!(ok);
    assert_eq!(out, "ii  3.2a-4ubuntu0.2\nii  3.2a-4ubuntu0.4\n");
}

/// Real: `dpkg-query -W -f='${db:Status-Abbrev} ${Version}' libc6` prints
/// `ii  2.35-0ubuntu3.11ii  2.35-0ubuntu3.11` (no newline, no separator).
#[test]
fn the_dpkg_query_stub_prints_records_back_to_back_without_a_newline() {
    let installed = format!("{}{}", row("3.2a-4ubuntu0.2"), row("3.2a-4ubuntu0.4"));
    let (ok, out, _) = query_stub(
        "render-flat",
        &installed,
        &["-W", "-f=${db:Status-Abbrev} ${Version}", "tmux"],
    );
    assert!(ok);
    assert_eq!(out, "ii  3.2a-4ubuntu0.2ii  3.2a-4ubuntu0.4");
}

/// Real: `dpkg-query -W -f='${Version}' libc6` prints `2.35-0ubuntu3.112.35-0ubuntu3.11`.
#[test]
fn the_dpkg_query_stub_version_only_format_runs_records_together() {
    let installed = format!("{}{}", row("3.2a-4ubuntu0.2"), row("3.2a-4ubuntu0.4"));
    let (ok, out, _) = query_stub(
        "render-version",
        &installed,
        &["-W", "-f=${Version}", "tmux"],
    );
    assert!(ok);
    assert_eq!(out, "3.2a-4ubuntu0.23.2a-4ubuntu0.4");
}

#[test]
fn the_dpkg_query_stub_refuses_a_field_it_does_not_know() {
    let (ok, out, err) = query_stub(
        "render-unknown",
        &row(PIN),
        &["-W", "-f=${Package}\\n", "tmux"],
    );
    assert!(!ok, "an unknown field must not pass silently");
    assert!(out.is_empty(), "{out:?}");
    assert!(err.contains("unknown field"), "{err}");
}

/// Real: `dpkg-query -W` for a package that is not installed exits 1 and prints
/// `dpkg-query: no packages found matching <pkg>` on stderr.
#[test]
fn the_dpkg_query_stub_exits_1_for_an_absent_package() {
    let (ok, out, err) = query_stub(
        "render-absent",
        "",
        &["-W", "-f=${db:Status-Abbrev} ${Version}\\n", "tmux"],
    );
    assert!(!ok);
    assert!(out.is_empty(), "{out:?}");
    assert!(err.contains("no packages found matching tmux"), "{err}");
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

#[path = "tests_package_minver/b.rs"]
mod b;
