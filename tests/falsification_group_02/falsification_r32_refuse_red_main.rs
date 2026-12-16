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

#[test]
fn multi_word_check_names_are_green_when_their_conclusion_is_success() {
    // GitHub check-run names contain spaces; the conclusion is the last field.
    let out = guard("CI / build success\nCI / test (linux) success\n");
    assert!(out.status.success(), "multi-word green names must pass");
}

#[test]
fn multi_word_check_name_with_failure_refuses() {
    let out = guard("CI / build failure\nlint success\n");
    assert!(
        !out.status.success(),
        "a failed multi-word check must refuse"
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("CI / build"));
}

#[test]
fn empty_conclusion_after_an_allowed_word_refuses() {
    // "deploy success " has a trailing space and no conclusion: it must not
    // be read as conclusion=success.
    let out = guard("ci success\ndeploy success \n");
    assert!(!out.status.success(), "an empty conclusion must refuse");
}

#[test]
fn all_skipped_or_neutral_refuses_because_no_check_succeeded() {
    let out = guard("a skipped\nb neutral\n");
    assert!(
        !out.status.success(),
        "no success at all is not proof of green"
    );
}

#[test]
fn cancelled_timed_out_and_action_required_refuse() {
    for state in ["cancelled", "timed_out", "action_required"] {
        let out = guard(&format!("ci success\nlint {state}\n"));
        assert!(!out.status.success(), "{state} must refuse");
    }
}

#[test]
fn whitespace_only_lines_are_not_check_runs() {
    let out = guard("ci success\n   \n");
    assert!(
        out.status.success(),
        "a blank line must not count as a check"
    );
}

#[test]
fn arguments_are_refused_not_ignored() {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/scripts/r32-refuse-red-main.sh"
    );
    let out = Command::new("bash")
        .arg(script)
        .arg("--bogus")
        .stdin(Stdio::null())
        .output()
        .expect("run guard");
    assert!(
        !out.status.success(),
        "an unknown argument must refuse, not be ignored"
    );
}

fn run_self_test() -> std::process::Output {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/scripts/r32-refuse-red-main.sh"
    );
    Command::new("bash")
        .arg(script)
        .arg("--self-test")
        .stdin(Stdio::null())
        .output()
        .expect("run guard self-test")
}

#[test]
fn self_test_passes_its_known_good_and_known_bad_inputs() {
    let out = run_self_test();
    assert!(
        out.status.success(),
        "--self-test must pass: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn empty_check_name_refuses() {
    // A malformed line with no name before the conclusion must not pass.
    let out = guard(" success\nci success\n");
    assert!(!out.status.success(), "an empty check name must refuse");
}

#[test]
fn whitespace_only_check_name_refuses() {
    let out = guard("   success\nci success\n");
    assert!(!out.status.success(), "a whitespace-only name must refuse");
}

#[test]
fn line_without_a_space_has_no_conclusion_and_refuses() {
    // "success" alone is a name with no conclusion: it must not read as green.
    let out = guard("success\nci success\n");
    assert!(
        !out.status.success(),
        "a line with no conclusion must refuse"
    );
}

#[test]
fn whitespace_only_stdin_refuses_as_no_check_runs() {
    let out = guard("   \n\t\n");
    assert!(!out.status.success(), "blank stdin carries no check runs");
}

#[test]
fn stale_and_startup_failure_refuse() {
    for state in ["stale", "startup_failure"] {
        let out = guard(&format!("ci success\nlint {state}\n"));
        assert!(!out.status.success(), "{state} must refuse");
    }
}
