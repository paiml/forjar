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
