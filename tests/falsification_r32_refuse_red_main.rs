//! forjar#1744 (R32 FS-0411-LR, spec row 4): a red main produces no tag and no
//! release. The guard reads one `name conclusion` line per check run on the
//! commit and refuses unless every check is success, skipped or neutral.
//! A null (still running) or any failure refuses.

use std::io::Write;
use std::process::{Command, Stdio};

fn guard(input: &str) -> std::process::Output {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/scripts/r32-refuse-red-main.sh"
    );
    let mut child = Command::new("bash")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn guard");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write stdin");
    child.wait_with_output().expect("wait guard")
}

#[test]
fn all_green_allows_the_build() {
    let out = guard("ci success\nlint success\nskip-me skipped\n");
    assert!(out.status.success(), "green main must pass the guard");
}

#[test]
fn one_failure_refuses_the_build() {
    let out = guard("ci success\nlint failure\n");
    assert!(!out.status.success(), "a failed check must refuse");
    assert!(String::from_utf8_lossy(&out.stderr).contains("lint"));
}

#[test]
fn still_running_check_refuses_the_build() {
    let out = guard("ci success\nproofs null\n");
    assert!(
        !out.status.success(),
        "a check with no conclusion must refuse"
    );
}

#[test]
fn empty_input_refuses_the_build() {
    let out = guard("");
    assert!(
        !out.status.success(),
        "no check runs means no proof of green"
    );
}

#[test]
fn final_line_without_newline_still_refuses() {
    // A red check on the last line, with no trailing newline, must not be dropped.
    let out = guard("ci success\nlint failure");
    assert!(!out.status.success(), "a red last line must refuse");
}
