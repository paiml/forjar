//! The child process of the merges command: which end is read, the deadline, a pipe kept open,
//! and the command with an invented `gh`. Every name is invented.

mod temp_folder;

use forjar_arbiter::feed::{parse, Reading};
use forjar_arbiter::github::{ask, MAX_ANSWER};
use serde_json::json;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use temp_folder::Folder;

/// A fresh folder for one test.
fn folder(name: &str) -> Folder {
    Folder::new(&format!("demo-github-{name}"))
}

/// Writes an invented program in shell and runs it through [`ask`].
fn run(dir: &Path, script: &str, secs: u64) -> Option<String> {
    let file = dir.join("program.sh");
    fs::write(&file, script).expect("write");
    let file = file.to_str().expect("a UTF-8 path").to_string();
    ask(Path::new("/bin/sh"), &[file], secs)
}

#[test]
fn exit_0_and_1_are_read_and_any_other_end_is_no_answer() {
    let dir = folder("ends");
    let said = run(&dir, "echo demo; echo planted >&2", 5);
    assert_eq!(said, Some("demo\n".into()));
    let one = run(&dir, "echo demo; exit 1", 5);
    assert_eq!(one, Some("demo\n".into()));
    let ends = ["exit 2", "exit 75", "exit 124", "exit 137", "kill -9 $$"];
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
    let held = dir.join("held");
    let script = format!("echo demo; sleep 9 & echo $! > '{}'", held.display());
    let start = Instant::now();
    assert_eq!(run(&dir, &script, 1), None);
    let took = start.elapsed();
    assert!(took < Duration::from_secs(8), "{took:?}");
    end_left(&held);
}

/// Ends the one process whose number `file` holds, so that a test leaves none behind.
fn end_left(file: &Path) {
    let pid = fs::read_to_string(file).expect("the process number");
    let _ = Command::new("kill").arg(pid.trim()).status();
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

const ASK: [&str; 3] = ["merges", "--repo", "demo-org/demo-a"];

#[test]
fn the_command_prints_the_count_of_its_repository() {
    let dir = folder("command");
    let node = r#"{"mergedAt":"$(date -u +%FT%TZ)","updatedAt":"$(date -u +%FT%TZ)"}"#;
    let answer = format!(r#"{{"data":{{"r0":{{"pullRequests":{{"nodes":[{node}]}}}}}}}}"#);
    fake_gh(&dir, &answer);
    let (code, out, _) = command(&dir, &ASK);
    assert_eq!((code, out.as_str()), (Some(0), "demo-org/demo-a 1\n"));
    fake_gh(&dir, r#"{"data":{"r0":null}}"#);
    let (code, out, _) = command(&dir, &ASK);
    let want = "demo-org/demo-a not measured\n";
    assert_eq!((code, out.as_str()), (Some(1), want));
}

#[test]
fn wrong_usage_ends_with_2() {
    let twice = ["merges", "--repo", "demo-org/a", "--repo", "demo-org/b"];
    let cases: [(&[&str], &str); 5] = [
        (&["merges"], "exactly one --repo"),
        (&["merges", "--repo"], "exactly one --repo"),
        (&["merges", "--demo"], "exactly one --repo"),
        (&twice, "exactly one --repo"),
        (&["merges", "--repo", "demo-a"], "bad repository"),
    ];
    for (args, said) in cases {
        let (code, out, err) = command(Path::new("/nonexistent"), args);
        assert_eq!((code, out.as_str()), (Some(2), ""), "{args:?}: {err}");
        assert!(err.contains(said), "{args:?}: {err}");
    }
}

/// A child process of this test, stopped when dropped.
struct Board(Child);

impl Drop for Board {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A board on `dir` with one repository and `dir` first on PATH, and its host and port.
fn board(dir: &Path) -> (Board, String) {
    board_of(dir, "demo-org/demo-a")
}

fn board_of(dir: &Path, repo: &str) -> (Board, String) {
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").expect("PATH"));
    let child = Command::new(env!("CARGO_BIN_EXE_forjar-arbiter"))
        .args(["board", "--repo", repo, "--arbiter-state"])
        .arg(dir)
        .args(["--port", "0"])
        .env("PATH", path)
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn");
    let mut board = Board(child);
    let out = board.0.stdout.take().expect("stdout");
    let mut line = String::new();
    BufReader::new(out).read_line(&mut line).expect("URL line");
    let authority = line.trim_end().strip_prefix("http://");
    let authority = authority.and_then(|u| u.strip_suffix("/feed.json"));
    (board, authority.expect("URL shape").to_string())
}

/// What the board at `authority` now says of its repository.
fn merged(authority: &str) -> Reading {
    fact(authority, "flow.demo-a.merged_60m")
}

fn fact(authority: &str, name: &str) -> Reading {
    let mut stream = TcpStream::connect(authority).expect("connect");
    let request = format!("GET /feed.json HTTP/1.1\r\nHost: {authority}\r\n\r\n");
    stream.write_all(request.as_bytes()).expect("send");
    let mut reply = String::new();
    stream.read_to_string(&mut reply).expect("reply");
    let (_, body) = reply.split_once("\r\n\r\n").expect("head ends");
    let feed = parse(body).expect("our own parse");
    feed.facts[name].value.clone()
}

#[test]
fn the_board_shows_what_gh_on_its_path_answers() {
    let dir = folder("served");
    let node = r#"{"mergedAt":"$(date -u +%FT%TZ)","updatedAt":"$(date -u +%FT%TZ)"}"#;
    let answer = format!(r#"{{"data":{{"r0":{{"pullRequests":{{"nodes":[{node}]}}}}}}}}"#);
    fake_gh(&dir, &answer);
    let (_board, authority) = board(&dir);
    let start = Instant::now();
    while merged(&authority) != Reading::Measured(json!(1)) {
        assert!(start.elapsed() < Duration::from_secs(8), "never measured");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_hanging_gh_does_not_hold_up_a_request_for_the_feed() {
    let dir = folder("hanging");
    fake_gh(&dir, "");
    let asked = dir.join("asked");
    let script = format!("#!/bin/sh\necho $$ > '{}'\nexec sleep 8\n", asked.display());
    fs::write(dir.join("gh"), script).expect("write");
    let (_board, authority) = board(&dir);
    let start = Instant::now();
    while !asked.exists() {
        assert!(start.elapsed() < Duration::from_secs(5), "gh was not run");
        thread::sleep(Duration::from_millis(20));
    }
    // gh is running now and has 8 s still to go.
    let start = Instant::now();
    assert_eq!(merged(&authority), Reading::NotMeasured);
    let took = start.elapsed();
    assert!(took < Duration::from_secs(2), "{took:?}");
    // Killing the board does not end its gh.
    end_left(&asked);
}

#[test]
fn a_repo_is_refused_on_the_board_without_a_state_folder_or_a_good_name() {
    let cases: [(&[&str], &str); 3] = [
        (
            &["board", "--demo", "--repo", "demo-org/demo-a"],
            "needs --arbiter-state",
        ),
        (
            &["board", "--arbiter-state", "d", "--repo", "demo-a"],
            "bad repository",
        ),
        (
            &["board", "--arbiter-state", "d", "--repo"],
            "unknown arguments",
        ),
    ];
    for (args, said) in cases {
        let (code, out, err) = command(Path::new("/nonexistent"), args);
        assert_eq!((code, out.as_str()), (Some(2), ""), "{args:?}: {err}");
        assert!(err.contains(said), "{args:?}: {err}");
    }
}

#[test]
fn a_timeout_that_does_not_end_is_killed_at_the_bound() {
    let dir = folder("stuck");
    let pid = dir.join("pid");
    // The program stops its own `timeout`, which then cannot end by itself.
    let script = format!("echo $PPID > '{}'; kill -STOP $PPID", pid.display());
    let start = Instant::now();
    assert_eq!(run(&dir, &script, 1), None);
    let took = start.elapsed();
    assert!(took < Duration::from_secs(10), "{took:?}");
    let pid = fs::read_to_string(&pid).expect("the process number");
    let left = Path::new("/proc").join(pid.trim()).exists();
    assert!(!left, "timeout was left behind");
}

/// A whole list with one green push run.
const SUITES: &str = r#"{"pageInfo":{"hasNextPage":false},"nodes":[{"status":"COMPLETED","conclusion":"SUCCESS","workflowRun":{"event":"push"}}]}"#;

#[test]
fn the_command_prints_what_is_said_of_a_main() {
    let dir = folder("main-command");
    let checks = r#"{"pageInfo":{"hasNextPage":false},"nodes":[{"name":"demo-job","status":"COMPLETED","conclusion":"SUCCESS"}]}"#;
    let commit = format!(
        r#"{{"committedDate":"$(date -u +%FT%TZ)","statusCheckRollup":{{"state":"SUCCESS","contexts":{checks}}},"checkSuites":{SUITES}}}"#
    );
    let history = format!(r#"{{"history":{{"nodes":[{commit}]}}}}"#);
    let answer = format!(r#"{{"data":{{"r0":{{"defaultBranchRef":{{"target":{history}}}}}}}}}"#);
    fake_gh(&dir, &answer);
    let ask = ["mains", "--repo", "demo-org/demo-a"];
    let (code, out, _) = command(&dir, &ask);
    let want = "demo-org/demo-a green, over 0m\n";
    assert_eq!((code, out.as_str()), (Some(0), want));
    fake_gh(&dir, r#"{"data":{"r0":null}}"#);
    let (code, out, _) = command(&dir, &ask);
    let want = "demo-org/demo-a not measured\n";
    assert_eq!((code, out.as_str()), (Some(1), want));
}

#[test]
fn the_board_holds_the_mains_beside_the_merges() {
    let dir = folder("served-main");
    // One answer that serves both queries.
    let checks = r#"{"pageInfo":{"hasNextPage":false},"nodes":[{"name":"demo-job","status":"COMPLETED","conclusion":"FAILURE"}]}"#;
    let commit = format!(
        r#"{{"committedDate":"$(date -u +%FT%TZ)","statusCheckRollup":{{"state":"FAILURE","contexts":{checks}}},"checkSuites":{SUITES}}}"#
    );
    let history = format!(r#"{{"history":{{"nodes":[{commit}]}}}}"#);
    let repo =
        format!(r#"{{"defaultBranchRef":{{"target":{history}}},"pullRequests":{{"nodes":[]}}}}"#);
    fake_gh(&dir, &format!(r#"{{"data":{{"r0":{repo}}}}}"#));
    let (_board, authority) = board(&dir);
    let start = Instant::now();
    while fact(&authority, "main.red") != Reading::Measured(json!(1)) {
        assert!(start.elapsed() < Duration::from_secs(8), "never measured");
        thread::sleep(Duration::from_millis(50));
    }
    let said = json!("red, over 0m: demo-job");
    assert_eq!(
        fact(&authority, "main.demo-a.state"),
        Reading::Measured(said)
    );
    assert_eq!(merged(&authority), Reading::Measured(json!(0)));
}

const FULL: &str = "demo-org/demo-a=full.yml#all tests";

/// An invented `gh` that runs `branch` when asked for the default branch, and else answers
/// with a green main, one failed full run and a commit 3 behind the head.
fn full_gh(dir: &Path, branch: &str) {
    let now = "$(date -u +%FT%TZ)";
    let checks = r#"{"pageInfo":{"hasNextPage":false},"nodes":[{"name":"demo-job","status":"COMPLETED","conclusion":"SUCCESS"}]}"#;
    let commit = format!(
        r#"{{"committedDate":"{now}","statusCheckRollup":{{"state":"SUCCESS","contexts":{checks}}},"checkSuites":{SUITES}}}"#
    );
    let main = format!(
        r#"{{"data":{{"r0":{{"defaultBranchRef":{{"target":{{"history":{{"nodes":[{commit}]}}}}}},"pullRequests":{{"nodes":[]}}}}}}}}"#
    );
    let run = format!(
        r#"{{"runs":[{{"id":1,"event":"schedule","status":"completed","conclusion":"failure","head_sha":"demo-sha","updated_at":"{now}"}}]}}"#
    );
    let jobs = format!(
        r#"{{"total":1,"jobs":[{{"name":"all tests","status":"completed","conclusion":"failure","completed_at":"{now}"}}]}}"#
    );
    let behind = r#"{"data":{"r0":{"defaultBranchRef":{"compare":{"behindBy":3}}}}}"#;
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in\n*compare*) cat <<END\n{behind}\nEND\n;;\n\
         *'defaultBranchRef {{ name }}'*) {branch};;\n*actions/workflows*) cat <<END\n{run}\nEND\n;;\n\
         *actions/runs/*) cat <<END\n{jobs}\nEND\n;;\n\
         *) cat <<END\n{main}\nEND\n;;\nesac\n"
    );
    let gh = dir.join("gh");
    fs::write(&gh, script).expect("write");
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).expect("mode");
}

#[test]
fn the_board_shows_a_red_full_run_beside_a_green_main() {
    let dir = folder("served-full");
    let named = r#"echo '{"data":{"r0":{"defaultBranchRef":{"name":"trunk"}}}}'"#;
    full_gh(&dir, named);
    let (_board, authority) = board_of(&dir, FULL);
    let start = Instant::now();
    while fact(&authority, "main.full_red") != Reading::Measured(json!(1))
        || fact(&authority, "main.red") != Reading::Measured(json!(0))
    {
        assert!(start.elapsed() < Duration::from_secs(8), "never measured");
        thread::sleep(Duration::from_millis(50));
    }
    let said = json!("red, 0m ago, 3 behind");
    let full = fact(&authority, "main.demo-a.full");
    assert_eq!(full, Reading::Measured(said));
    let state = json!("green, over 0m");
    let got = fact(&authority, "main.demo-a.state");
    assert_eq!(got, Reading::Measured(state));
}

#[test]
fn a_full_run_call_that_hangs_holds_up_nothing_and_ends_after_the_board() {
    let dir = folder("hanging-full");
    let asked = dir.join("asked");
    full_gh(
        &dir,
        &format!("echo $$ > '{}'; exec sleep 60", asked.display()),
    );
    let (board, authority) = board_of(&dir, FULL);
    let start = Instant::now();
    while fact(&authority, "main.red") != Reading::Measured(json!(0)) || !asked.exists() {
        assert!(start.elapsed() < Duration::from_secs(8), "never measured");
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(fact(&authority, "main.full_red"), Reading::NotMeasured);
    drop(board);
    // The call ends at its own deadline, with no board to wait for it.
    let pid = fs::read_to_string(&asked).expect("the process number");
    let process = Path::new("/proc").join(pid.trim());
    let start = Instant::now();
    while process.exists() {
        assert!(start.elapsed() < Duration::from_secs(20), "left behind");
        thread::sleep(Duration::from_millis(100));
    }
}
