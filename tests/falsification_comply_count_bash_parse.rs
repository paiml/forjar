//! `scripts/ratchets/comply-count.sh` reads `pmat comply check` output in bash,
//! not python3 (paiml/forjar#2008). The fake `pmat` prints `$COMPLY_JSON` through
//! the format `$COMPLY_FMT`, so a test can put a NUL byte in the output.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

const SCRIPT: &str = include_str!("../scripts/ratchets/comply-count.sh");

/// Runs the script for `id` in a temp repo root whose `pmat` prints `json`.
fn run(json: &str, id: &str, env: &[(&str, &str)]) -> (i32, String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let ratchets = root.join("scripts/ratchets");
    std::fs::create_dir_all(&ratchets).expect("mkdir");
    std::fs::write(ratchets.join("comply-count.sh"), SCRIPT).expect("script");
    let shim = root.join("pmat");
    let body = "#!/usr/bin/env bash\n[ \"${1:-}\" = comply ] || exit 2\nprintf \"${COMPLY_FMT:-%s}\" \"$COMPLY_JSON\"\n";
    std::fs::write(&shim, body).expect("shim");
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let host_path = std::env::var("PATH").unwrap_or_default();
    let out = Command::new("bash")
        .arg(ratchets.join("comply-count.sh"))
        .arg(id)
        .env("PATH", format!("{}:{host_path}", root.display()))
        .env("COMPLY_JSON", json)
        .env_remove("COMPLY_COUNT_ACTIVE")
        .envs(env.iter().copied())
        .output()
        .expect("run comply-count");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (
        out.status.code().unwrap_or(-1),
        text(&out.stdout),
        text(&out.stderr),
    )
}

const FAIL: &str = r#""status":"fail""#;
const ESCAPED_STATUS: &str = "\"status\":\"\x5cu0070ass\"";
const ESCAPED_DUP_KEY: &str = "\"status\":\"fail\",\"st\x5cu0061tus\":\"pass\"";

/// Each row: the check's members, its message, the exit code, the stdout.
/// A refusal prints nothing. `\x5c` is a backslash: an escaped key or value.
const CASES: [(&str, &str, i32, &str); 9] = [
    (FAIL, "44 finding(s)", 0, "44\n"),
    (FAIL, "007 findings", 0, "7\n"),
    (FAIL, "000 findings", 0, "0\n"),
    (FAIL, "999999999999999 findings", 0, "999999999999999\n"),
    (FAIL, "9999999999999999 findings", 1, ""),
    (FAIL, "４４ findings", 1, ""),
    (r#""status":"skip""#, "3 findings", 1, ""),
    (ESCAPED_STATUS, "3 findings", 1, ""),
    (ESCAPED_DUP_KEY, "3 findings", 1, ""),
];

#[test]
fn the_matched_check_is_read_literally_or_refused() {
    for &(members, msg, code, stdout) in &CASES {
        let json = format!(r#"{{"checks":[{{"name":"CB-2110: x",{members},"message":"{msg}"}}]}}"#);
        let (got, out, err) = run(&json, "CB-2110", &[("LC_ALL", "en_US.UTF-8")]);
        assert_eq!((got, out.as_str()), (code, stdout), "{members}: {err}");
    }
}

#[test]
fn a_passing_check_reports_zero_whatever_the_field_order() {
    let json = r#"{"checks":[{"status":"pass","message":"clean","name":"CB-2110: x"}]}"#;
    let (code, out, err) = run(json, "CB-2110", &[]);
    assert_eq!((code, out.as_str()), (0, "0\n"), "stderr: {err}");
}

#[test]
fn a_message_without_a_count_is_unmeasurable_not_zero() {
    let json = r#"{"checks":[{"name":"CB-2110: x","status":"warn","message":"no count here"}]}"#;
    let (code, out, err) = run(json, "CB-2110", &[]);
    assert_eq!((code, out.as_str()), (1, ""), "stderr: {err}");
    assert!(err.contains("carries no finding count"), "stderr: {err}");
}

#[test]
fn an_id_the_roster_does_not_carry_fails_closed() {
    let json = r#"{"checks":[{"name":"CB-9999: y","status":"fail","message":"3 findings"}]}"#;
    let (code, out, err) = run(json, "CB-2110", &[]);
    assert_eq!((code, out.as_str()), (1, ""), "stderr: {err}");
    assert!(err.contains("no check named CB-2110"), "stderr: {err}");
}

#[test]
fn the_first_matching_check_decides() {
    let json = r#"{"checks":[{"name":"CB-2110: x","status":"fail","message":"3 findings"},{"name":"CB-2110: y","status":"pass","message":""}]}"#;
    let (code, out, err) = run(json, "CB-2110", &[]);
    assert_eq!((code, out.as_str()), (0, "3\n"), "stderr: {err}");
}

#[test]
fn a_nul_byte_in_pmat_output_is_refused() {
    let json = r#"{"checks":[{"name":"CB-2110: x","status":"fail","message":"4 findings"}]}"#;
    let (code, out, err) = run(json, "CB-2110", &[("COMPLY_FMT", "%s\\x00")]);
    assert_eq!((code, out.as_str()), (1, ""), "stderr: {err}");
    assert!(err.contains("NUL byte in pmat output"), "stderr: {err}");
}

#[test]
fn the_script_contains_no_python() {
    assert!(
        !SCRIPT.contains("python3"),
        "comply-count.sh must not call python3 (#2008)"
    );
}
