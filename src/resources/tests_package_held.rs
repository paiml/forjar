//! forjar#2542: a package on hold (`apt-mark hold`) is installed. `dpkg -l` shows it as `hi`.
//!
//! The generated scripts run under a real `bash` with stub `dpkg`, `dpkg-query`, `apt-get` and
//! `sudo` first on PATH. The stub database is one line, `<state> <version>`, or nothing.

use super::package::*;
use super::package_check::check_script;
use super::tests_package::make_apt_resource;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

const STUBS: &[(&str, &str)] = &[
    ("sudo", "#!/bin/sh\nexec \"$@\"\n"),
    (
        "dpkg",
        "#!/bin/bash\n[ \"$1\" = -l ] || exec /usr/bin/dpkg \"$@\"\n\
         [ -n \"$ROW\" ] || exit 1\nset -- $ROW \"$2\"\necho \"$1  $3 $2 amd64\"\n",
    ),
    (
        "dpkg-query",
        "#!/bin/bash\n[ -n \"$ROW\" ] || exit 1\n\
         case \"$*\" in *Abbrev*) echo \"$ROW\" ;; *) echo \"${ROW#* }\" ;; esac\n",
    ),
    // The real one refuses to touch a held package under `-y` and exits 100.
    (
        "apt-get",
        "#!/bin/sh\necho \"$1\" >>\"$LOG\"\n\
         case \"$1 $ROW\" in update*) ;; *\" hi \"*) echo 'E: Held packages were changed' >&2; exit 100 ;; esac\n",
    ),
];

/// Run `script` with the package in state `row`; exit code, output and the apt-get calls.
fn run(script: &str, row: &str) -> (i32, String, String) {
    let dir = tempfile::tempdir().unwrap();
    for (name, body) in STUBS {
        let p = dir.path().join(name);
        std::fs::write(&p, body).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let log = dir.path().join("log");
    let out = Command::new("bash")
        .args(["-c", script])
        .env("PATH", format!("{}:/usr/bin:/bin", dir.path().display()))
        .env("ROW", row)
        .env("LOG", &log)
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].concat();
    (
        out.status.code().unwrap(),
        String::from_utf8(text).unwrap(),
        std::fs::read_to_string(log).unwrap_or_default(),
    )
}

fn script(state: &str, version: Option<&str>) -> String {
    let mut r = make_apt_resource(&["jre"]);
    r.state = Some(state.to_string());
    r.version = version.map(str::to_string);
    apply_script(&r)
}

#[test]
fn the_check_counts_a_held_package_as_installed_and_a_removed_one_not() {
    let s = check_script(&make_apt_resource(&["jre"]));
    for (row, code) in [("ii 17.0", 0), ("hi 17.0", 0), ("rc 17.0", 1), ("", 1)] {
        let (rc, out, _) = run(&s, row);
        assert_eq!(rc, code, "{row}: {out}");
    }
}

#[test]
fn a_held_package_at_the_declared_version_needs_no_install() {
    for version in [None, Some("17.0"), Some(">=16")] {
        for row in ["ii 17.0", "hi 17.0"] {
            let (rc, out, apt) = run(&script("present", version), row);
            assert_eq!((rc, apt.as_str()), (0, ""), "{version:?} {row}: {out}");
        }
        let (rc, _, apt) = run(&script("present", version), "rc 17.0");
        assert_ne!(rc, 0, "{version:?}: the stub installs nothing");
        assert_eq!(apt, "update\ninstall\n", "{version:?}");
    }
}

#[test]
fn a_held_package_at_another_version_fails_and_says_held() {
    let (rc, out, _) = run(&script("present", Some("18.0")), "hi 17.0");
    assert_ne!(rc, 0);
    assert!(out.contains("Held packages"), "{out}");
}

#[test]
fn a_held_package_that_must_be_absent_is_not_reported_as_gone() {
    let (rc, out, apt) = run(&script("absent", None), "hi 17.0");
    assert_eq!((rc, apt.as_str()), (100, "remove\n"), "{out}");
    assert!(out.contains("Held packages"), "{out}");
}

// Format-aware `dpkg-query` stub for `state_query_script` drift tests (#2590).
// Renders `${db:Status-Abbrev}`, `${Package}`, `${Version}`, `\t`, and `\n`
// from `DB` lines of `<status>\t<pkg>=<ver>`, exiting 1 when no row matches.
const DPKG_QUERY_FMT_STUB: &str = r#"#!/bin/bash
fmt=""
pkg=""
while [ $# -gt 0 ]; do
  case "$1" in
    -W) shift ;;
    -f) fmt="$2"; shift 2 ;;
    -f=*) fmt="${1#-f=}"; shift ;;
    *) pkg="$1"; shift ;;
  esac
done
found=0
while IFS=$'\t' read -r st rest; do
  [ -n "$rest" ] || continue
  p="${rest%%=*}"
  v="${rest#*=}"
  if [ "$p" = "$pkg" ]; then
    out="$fmt"
    out="${out//\$\{db:Status-Abbrev\}/$st}"
    out="${out//\$\{Package\}/$p}"
    out="${out//\$\{Version\}/$v}"
    out="${out//\\t/$'\t'}"
    out="${out//\\n/$'\n'}"
    printf '%s' "$out"
    found=1
  fi
done <<< "$DB"
if [ "$found" -eq 0 ]; then
  echo "dpkg-query: no packages found matching $pkg" >&2
  exit 1
fi
"#;

fn run_state_query(shell: &str, flags: &[&str], script: &str, db: &str) -> (i32, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let stub = dir.path().join("dpkg-query");
    std::fs::write(&stub, DPKG_QUERY_FMT_STUB).unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let out = Command::new(shell)
        .args(flags)
        .arg(script)
        .env("PATH", format!("{}:/usr/bin:/bin", dir.path().display()))
        .env("DB", db)
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn assert_state_query(pkgs: &[&str], db: &str, expected: &str) {
    let s = state_query_script(&make_apt_resource(pkgs));
    let shells: &[(&str, &[&str])] = &[
        ("bash", &["-euo", "pipefail", "-c"]),
        ("sh", &["-eu", "-c"]),
    ];
    for &(shell, flags) in shells {
        let (rc, stdout, stderr) = run_state_query(shell, flags, &s, db);
        assert_eq!(
            (rc, stdout.as_str()),
            (0, expected),
            "{shell} db={db:?} stderr={stderr:?}"
        );
    }
}

#[test]
fn state_query_reports_installed_and_held_apt_packages() {
    for db in ["ii \tjre=17.0", "hi \tjre=17.0"] {
        assert_state_query(&["jre"], db, "jre=17.0\n");
    }
}

#[test]
fn state_query_reports_missing_for_rc_unpacked_reinstreq_and_absent() {
    for db in ["rc \tjre=17.0", "iU \tjre=17.0", "iiR\tjre=17.0", ""] {
        assert_state_query(&["jre"], db, "jre=MISSING\n");
    }
}

#[test]
fn state_query_handles_multiarch_mixed_and_all_rc_rows() {
    assert_state_query(
        &["libc6"],
        "ii \tlibc6=2.35\nrc \tlibc6=2.35",
        "libc6=2.35\n",
    );
    assert_state_query(
        &["libc6"],
        "rc \tlibc6=2.35\nrc \tlibc6=2.35",
        "libc6=MISSING\n",
    );
}

#[test]
fn state_query_handles_multi_package_mixed_ii_and_rc() {
    assert_state_query(
        &["jre", "curl"],
        "ii \tjre=17.0\nrc \tcurl=7.81.0",
        "jre=17.0\ncurl=MISSING\n",
    );
}

#[test]
fn state_query_script_passes_bashrs_purifier_validation() {
    let s = state_query_script(&make_apt_resource(&["jre", "curl"]));
    crate::core::purifier::validate_script(&s).expect("state_query_script must pass purifier");
}
