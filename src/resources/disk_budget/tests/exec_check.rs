//! `forjar check` judges by the exit code, so the check exits 0 only for the declared state.

use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

/// Run the check with a `df` that prints `line`, and with the installed files looked for
/// in `dir`. Returns the exit code and the first word on stdout.
fn check(dir: &Path, r: &Resource, line: &str) -> (Option<i32>, String) {
    let df = dir.join("df");
    std::fs::write(&df, format!("#!/bin/sh\necho header\necho '{line}'\n")).unwrap();
    std::fs::set_permissions(&df, std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = check_script(r)
        .replace(&script_path("/"), dir.join("reaper").to_str().unwrap())
        .replace(&service_path("/"), dir.join("unit").to_str().unwrap())
        .replace(&timer_path("/"), dir.join("timer").to_str().unwrap());
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    let out = Command::new("sh")
        .args(["-c", &script])
        .env("PATH", path)
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    (out.status.code(), text.trim().to_string())
}

const FREE: &str = "/dev/stub 4 3 60000000 10% /";

#[test]
fn the_check_passes_only_an_installed_budget_below_its_limit() {
    let dir = tempfile::tempdir().unwrap();
    let r = res();
    let absent = (Some(1), "absent".to_string());
    for file in ["reaper", "unit", "timer"] {
        assert_eq!(check(dir.path(), &r, FREE), absent, "without {file}");
        std::fs::write(dir.path().join(file), "").unwrap();
    }
    for file in ["reaper", "unit", "timer"] {
        let path = dir.path().join(file);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(check(dir.path(), &r, FREE), absent, "only {file} gone");
        std::fs::write(&path, "").unwrap();
    }
    for free in ["-", "abc"] {
        let got = check(dir.path(), &r, &format!("/dev/stub 4 3 {free} 10% /"));
        assert_eq!(got, (Some(1), "unmeasured".to_string()), "free {free:?}");
    }
    // With no percentage on the line nothing is read.
    let short = check(dir.path(), &r, "/dev/stub 4 3 42");
    assert_eq!(short, (Some(1), "unmeasured".to_string()));
    let negative = check(dir.path(), &r, "/dev/stub 4 3 -5000 84% /");
    assert_eq!(negative, (Some(0), "present".to_string()));
    for (used, code, word) in [
        ("10%", 0, "present"),
        ("84%", 0, "present"),
        ("85%", 1, "over-budget"),
        ("100%", 1, "over-budget"),
        ("-", 1, "unmeasured"),
        ("101%", 1, "unmeasured"),
        ("", 1, "unmeasured"),
    ] {
        let line = format!("/dev/stub 4 3 60000000 {used}");
        let got = check(dir.path(), &r, &line);
        assert_eq!(got, (Some(code), word.to_string()), "{used}");
    }
}

#[test]
fn a_space_in_a_name_does_not_move_the_columns() {
    let dir = tempfile::tempdir().unwrap();
    let r = res();
    for file in ["reaper", "unit", "timer"] {
        std::fs::write(dir.path().join(file), "").unwrap();
    }
    for (line, code, word) in [
        ("//nas/My Share 900 900 0 100% /mnt/s", 1, "over-budget"),
        ("//nas/My Share 900 860 40 96% /mnt/s", 1, "over-budget"),
        ("//nas/My Share 900 9 891 1% /mnt/s", 0, "present"),
        ("//nas/My 7 Share 900 860 40 96% /mnt/s", 1, "over-budget"),
        ("/dev/stub 900 860 40 96% /mnt/1 2 3 4% x", 1, "over-budget"),
        ("//nas/My Share 900 860 - 96% /mnt/s", 1, "unmeasured"),
    ] {
        let got = check(dir.path(), &r, line);
        assert_eq!(got, (Some(code), word.to_string()), "{line}");
    }
}

#[test]
fn a_budget_declared_absent_passes_only_when_nothing_is_left() {
    let dir = tempfile::tempdir().unwrap();
    let r = Resource {
        state: Some("absent".into()),
        ..res()
    };
    assert_eq!(check(dir.path(), &r, FREE), (Some(0), "absent".to_string()));
    for left in ["reaper", "unit", "timer"] {
        let file = dir.path().join(left);
        std::fs::write(&file, "").unwrap();
        let got = check(dir.path(), &r, FREE);
        assert_eq!(got, (Some(1), "present".to_string()), "{left}");
        std::fs::remove_file(&file).unwrap();
    }
}
