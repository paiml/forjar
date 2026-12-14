//! Verdict tests. A stub `pv` script stands in for the real binary so each
//! exit code is produced on purpose. The real binary is exercised by
//! `tests/hook_real_pv.rs`.

use super::{judge, CONFORMS, NOTHING_JUDGED, NOT_MEASURED, VIOLATION};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn event(command: &str) -> String {
    serde_json::json!({
        "tool_name": "Bash",
        "tool_input": { "command": command }
    })
    .to_string()
}

fn stub_pv(dir: &Path, name: &str, exit: i32) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\nexit {exit}\n")).expect("write stub");
    let mut perms = fs::metadata(&path).expect("stat stub").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("chmod stub");
    path
}

fn shapes_dir(dir: &Path) -> PathBuf {
    let shapes = dir.join("shapes");
    fs::create_dir_all(&shapes).expect("mkdir shapes");
    fs::write(shapes.join("one.yaml"), "shapes: []\n").expect("write shape");
    shapes
}

#[test]
fn stub_exit_codes_map_to_verdicts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let shapes = shapes_dir(dir.path());
    for (exit, want) in [
        (0, CONFORMS),
        (1, VIOLATION),
        (2, NOT_MEASURED),
        (3, NOTHING_JUDGED),
    ] {
        let pv = stub_pv(dir.path(), &format!("pv-{exit}"), exit);
        let verdict = judge(&event("git status"), &shapes, &pv);
        assert_eq!(verdict.code, want, "stub exit {exit}: {}", verdict.reason);
    }
}

#[test]
fn unexpected_pv_exit_code_is_not_measured() {
    let dir = tempfile::tempdir().expect("tempdir");
    let shapes = shapes_dir(dir.path());
    let pv = stub_pv(dir.path(), "pv-7", 7);
    assert_eq!(judge(&event("git status"), &shapes, &pv).code, NOT_MEASURED);
}

#[test]
fn missing_pv_binary_is_not_measured() {
    let dir = tempfile::tempdir().expect("tempdir");
    let shapes = shapes_dir(dir.path());
    let pv = dir.path().join("no-such-pv");
    assert_eq!(judge(&event("git status"), &shapes, &pv).code, NOT_MEASURED);
}

#[test]
fn missing_shapes_directory_is_not_measured() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pv = stub_pv(dir.path(), "pv-0", 0);
    let verdict = judge(&event("git status"), &dir.path().join("absent"), &pv);
    assert_eq!(verdict.code, NOT_MEASURED, "{}", verdict.reason);
}

#[test]
fn empty_shapes_directory_is_nothing_judged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let shapes = dir.path().join("empty");
    fs::create_dir_all(&shapes).expect("mkdir");
    let pv = stub_pv(dir.path(), "pv-0", 0);
    assert_eq!(
        judge(&event("git status"), &shapes, &pv).code,
        NOTHING_JUDGED
    );
}

#[test]
fn non_bash_tool_is_nothing_judged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let shapes = shapes_dir(dir.path());
    let pv = stub_pv(dir.path(), "pv-1", 1);
    let json = r#"{"tool_name":"Edit","tool_input":{}}"#;
    assert_eq!(judge(json, &shapes, &pv).code, NOTHING_JUDGED);
}

#[test]
fn malformed_event_is_not_measured() {
    let dir = tempfile::tempdir().expect("tempdir");
    let shapes = shapes_dir(dir.path());
    let pv = stub_pv(dir.path(), "pv-0", 0);
    assert_eq!(judge("{oops", &shapes, &pv).code, NOT_MEASURED);
}

#[test]
fn unmodelled_shell_is_not_measured_even_when_pv_would_pass() {
    let dir = tempfile::tempdir().expect("tempdir");
    let shapes = shapes_dir(dir.path());
    let pv = stub_pv(dir.path(), "pv-0", 0);
    assert_eq!(
        judge(&event("git push origin $BRANCH"), &shapes, &pv).code,
        NOT_MEASURED
    );
}

#[test]
fn any_violation_beats_a_pass_from_another_shape() {
    let dir = tempfile::tempdir().expect("tempdir");
    let shapes = dir.path().join("two");
    fs::create_dir_all(&shapes).expect("mkdir");
    fs::write(shapes.join("a.yaml"), "shapes: []\n").expect("write");
    fs::write(shapes.join("b.yaml"), "shapes: []\n").expect("write");
    // A stub that answers 1 only for shape b, decided by its argument list.
    let script = dir.path().join("pv-mixed");
    fs::write(
        &script,
        "#!/bin/sh\ncase \"$3\" in *b.yaml) exit 1;; esac\nexit 0\n",
    )
    .expect("write mixed stub");
    let mut perms = fs::metadata(&script).expect("stat").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&script, perms).expect("chmod");
    let verdict = judge(&event("git status"), &shapes, &script);
    assert_eq!(verdict.code, VIOLATION, "{}", verdict.reason);
}

#[test]
fn facts_file_is_removed_after_judging() {
    let dir = tempfile::tempdir().expect("tempdir");
    let shapes = shapes_dir(dir.path());
    let pv = stub_pv(dir.path(), "pv-0", 0);
    let before = leftover_facts();
    let _ = judge(&event("git status"), &shapes, &pv);
    assert_eq!(leftover_facts(), before);
}

fn leftover_facts() -> usize {
    fs::read_dir(std::env::temp_dir())
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with(&format!("forjar-agent-facts-{}-", std::process::id()))
                })
                .count()
        })
        .unwrap_or(0)
}
