//! The child process of the merges command: which end is read, the deadline, a pipe kept open,
//! and the command with an invented `gh`. Every name is invented.

use forjar_arbiter::github::{ask, MAX_ANSWER};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

/// A fresh folder for one test.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("demo-github-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("folder");
    dir
}

/// Writes an invented program in shell and runs it through [`ask`].
fn run(dir: &Path, script: &str, secs: u64) -> Option<String> {
    let file = dir.join("program.sh");
    fs::write(&file, script).expect("write");
    let file = file.to_str().expect("a UTF-8 path").to_string();
    ask(Path::new("/bin/sh"), &[file], secs)
}

#[test]
fn only_exit_0_is_read() {
    let dir = folder("ends");
    let said = run(&dir, "echo demo; echo planted >&2", 5);
    assert_eq!(said, Some("demo\n".into()));
    let ends = ["exit 1", "exit 75", "exit 124", "kill -9 $$"];
    for end in ends {
        assert_eq!(run(&dir, &format!("echo demo; {end}"), 5), None, "{end}");
    }
    let big = format!("head -c {} /dev/zero", MAX_ANSWER + 1);
    assert_eq!(run(&dir, &big, 5), None);
    assert_eq!(ask(Path::new("no-such-demo-program"), &[], 5), None);
}

/// Runs a program that waits past its deadline of 1 s and has a child that would write a file
/// 4 s after the start; all of them end by themselves within 8 s. Gives whether the file is
/// there after 5 s.
fn child_lived_on(name: &str, first: &str, most: u64) -> bool {
    let dir = folder(name);
    let mark = dir.join("mark");
    let script = format!("{first}\n(sleep 4; : > '{}') &\nsleep 8\n", mark.display());
    let start = Instant::now();
    assert_eq!(run(&dir, &script, 1), None);
    let took = start.elapsed();
    assert!(took < Duration::from_secs(most), "{took:?}");
    thread::sleep(Duration::from_secs(5).saturating_sub(start.elapsed()));
    mark.exists()
}

#[test]
fn a_program_that_obeys_term_ends_with_its_child() {
    assert!(!child_lived_on("term", "", 4), "the child lived on");
}

/// Only the answer is bounded for a program that ignores TERM. GNU `timeout` ends its
/// children too; another one may not, and then they hold our end until the bound.
#[test]
fn a_program_that_ignores_term_gives_no_answer_within_the_bound() {
    let version = Command::new("timeout").arg("--version").output();
    let version = version.expect("timeout").stdout;
    let gnu = String::from_utf8_lossy(&version).contains("GNU");
    // Written past the capture of the test harness, so that a skip is seen.
    let case = if gnu { "checked" } else { "NOT CHECKED" };
    let _ = writeln!(std::io::stderr(), "GNU timeout: {gnu}; child's end {case}");
    let lived = child_lived_on("ignored", "trap '' TERM", 8);
    assert!(!(gnu && lived), "the child lived on");
}

#[test]
fn a_child_that_keeps_the_pipe_open_ends_the_reading_at_the_bound() {
    // The program ends well at once; its child holds standard output for 9 s more.
    let dir = folder("held");
    let start = Instant::now();
    assert_eq!(run(&dir, "echo demo; sleep 9 &", 1), None);
    let took = start.elapsed();
    assert!(took < Duration::from_secs(8), "{took:?}");
}

/// Runs the built command with `dir` first on PATH.
fn command(dir: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").expect("PATH"));
    let out = Command::new(env!("CARGO_BIN_EXE_forjar-arbiter"))
        .args(args)
        .env("PATH", path)
        .output()
        .expect("run");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

/// An invented `gh` that prints `answer`.
fn fake_gh(dir: &Path, answer: &str) {
    let gh = dir.join("gh");
    fs::write(&gh, format!("#!/bin/sh\ncat <<END\n{answer}\nEND\n")).expect("write");
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).expect("mode");
}

const ASK_TWO: [&str; 5] = [
    "merges",
    "--repo",
    "demo-org/demo-a",
    "--repo",
    "demo-two/demo-a",
];

#[test]
fn the_command_prints_one_line_per_repository() {
    let dir = folder("command");
    let node = r#"{"mergedAt":"$(date -u +%FT%TZ)","updatedAt":"$(date -u +%FT%TZ)"}"#;
    let repo = |nodes: &str| format!(r#"{{"pullRequests":{{"nodes":[{nodes}]}}}}"#);
    let (one, none) = (repo(node), repo(""));
    fake_gh(&dir, &format!(r#"{{"data":{{"r0":{one},"r1":{none}}}}}"#));
    let (code, out, _) = command(&dir, &ASK_TWO);
    assert_eq!(out, "demo-org/demo-a 1\ndemo-two/demo-a 0\n");
    assert_eq!(code, Some(0));
    fake_gh(&dir, &format!(r#"{{"data":{{"r0":{one},"r1":null}}}}"#));
    let (code, out, _) = command(&dir, &ASK_TWO);
    let want = "demo-org/demo-a not measured\ndemo-two/demo-a not measured\n";
    assert_eq!((code, out.as_str()), (Some(1), want));
}

#[test]
fn wrong_usage_ends_with_2() {
    let cases: [(&[&str], &str); 4] = [
        (&["merges"], "needs --repo"),
        (&["merges", "--repo"], "needs --repo"),
        (&["merges", "--demo"], "needs --repo"),
        (&["merges", "--repo", "demo-a"], "bad repository"),
    ];
    for (args, said) in cases {
        let (code, out, err) = command(Path::new("/nonexistent"), args);
        assert_eq!((code, out.as_str()), (Some(2), ""), "{args:?}: {err}");
        assert!(err.contains(said), "{args:?}: {err}");
    }
}
