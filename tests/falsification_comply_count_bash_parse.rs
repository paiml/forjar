//! `scripts/ratchets/comply-count.sh` reads `pmat comply check` output in bash,
//! not python3: the burst runner images carry no python3 (paiml/forjar#2008).
//! The fake `pmat` on PATH answers `comply` with `$COMPLY_JSON`.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

const SCRIPT: &str = include_str!("../scripts/ratchets/comply-count.sh");

/// Runs the script for `id` in a temp repo root whose `pmat` prints `json`.
fn run(json: &str, id: &str) -> (i32, String, String) {
    run_with_env(json, id, &[])
}

/// As `run`, with `env` set on top of the helper's own environment.
fn run_with_env(json: &str, id: &str, env: &[(&str, &str)]) -> (i32, String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let ratchets = root.join("scripts/ratchets");
    std::fs::create_dir_all(&ratchets).expect("mkdir");
    std::fs::write(ratchets.join("comply-count.sh"), SCRIPT).expect("script");
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).expect("mkdir bin");
    let shim = bin.join("pmat");
    let body =
        "#!/usr/bin/env bash\n[ \"${1:-}\" = comply ] || exit 2\nprintf '%s' \"$COMPLY_JSON\"\n";
    std::fs::write(&shim, body).expect("shim");
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut cmd = Command::new("bash");
    cmd.arg(ratchets.join("comply-count.sh"))
        .arg(id)
        .current_dir(root)
        .env("PATH", path)
        .env("COMPLY_JSON", json)
        .env_remove("COMPLY_COUNT_ACTIVE")
        .envs(env.iter().copied());
    let out = cmd.output().expect("run comply-count");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.code().unwrap_or(-1), stdout, stderr)
}

const FAIL_44: &str = r#"{"checks":[{"name":"CB-2110: x","status":"fail","message":"44 finding(s) — ORPHAN-ROADMAP 24"}]}"#;

#[test]
fn a_failing_check_reports_its_leading_finding_count() {
    let (code, out, err) = run(FAIL_44, "CB-2110");
    assert_eq!((code, out.as_str()), (0, "44\n"), "stderr: {err}");
}

#[test]
fn a_passing_check_reports_zero_whatever_the_field_order() {
    let json = r#"{"checks":[{"status":"pass","message":"clean","name":"CB-2110: x"}]}"#;
    let (code, out, err) = run(json, "CB-2110");
    assert_eq!((code, out.as_str()), (0, "0\n"), "stderr: {err}");
}

#[test]
fn a_message_without_a_count_is_unmeasurable_not_zero() {
    let json = r#"{"checks":[{"name":"CB-2110: x","status":"warn","message":"no count here"}]}"#;
    let (code, out, err) = run(json, "CB-2110");
    assert_eq!((code, out.as_str()), (1, ""), "stderr: {err}");
    assert!(err.contains("carries no finding count"), "stderr: {err}");
}

#[test]
fn an_id_the_roster_does_not_carry_fails_closed() {
    let json = r#"{"checks":[{"name":"CB-9999: y","status":"fail","message":"3 findings"}]}"#;
    let (code, out, err) = run(json, "CB-2110");
    assert_eq!((code, out.as_str()), (1, ""), "stderr: {err}");
    assert!(err.contains("no check named CB-2110"), "stderr: {err}");
}

#[test]
fn the_first_matching_check_decides() {
    let json = r#"{"checks":[{"name":"CB-2110: x","status":"fail","message":"3 findings"},{"name":"CB-2110: y","status":"pass","message":""}]}"#;
    let (code, out, err) = run(json, "CB-2110");
    assert_eq!((code, out.as_str()), (0, "3\n"), "stderr: {err}");
}

const TOO_LONG: &str = r#"{"checks":[{"name":"CB-2110: x","status":"fail","message":"18446744073709551616 findings"}]}"#;
const FIFTEEN_DIGITS: &str =
    r#"{"checks":[{"name":"CB-2110: x","status":"fail","message":"999999999999999 findings"}]}"#;

#[test]
fn a_count_too_long_to_read_is_refused_not_wrapped() {
    let (code, out, err) = run(TOO_LONG, "CB-2110");
    assert_eq!((code, out.as_str()), (1, ""), "stderr: {err}");
    assert!(err.contains("too long"), "stderr: {err}");
}

#[test]
fn a_fifteen_digit_count_is_printed_as_written() {
    let (code, out, err) = run(FIFTEEN_DIGITS, "CB-2110");
    assert_eq!(
        (code, out.as_str()),
        (0, "999999999999999\n"),
        "stderr: {err}"
    );
}

#[test]
fn a_fullwidth_digit_count_is_refused_under_a_utf8_locale() {
    let json = r#"{"checks":[{"name":"CB-2110: x","status":"fail","message":"４４ findings"}]}"#;
    let (code, out, err) = run_with_env(json, "CB-2110", &[("LC_ALL", "en_US.UTF-8")]);
    assert_eq!((code, out.as_str()), (1, ""), "stderr: {err}");
    assert!(err.contains("no finding count"), "stderr: {err}");
}

#[test]
fn the_script_contains_no_python() {
    assert!(
        !SCRIPT.contains("python3"),
        "comply-count.sh must not call python3 (#2008)"
    );
}
