//! Unit tests for `src/cli/permission_deny.rs`: `contracts/permission-deny-v1.yaml`.

use super::commands::PermissionDenyArgs;
use super::permission_deny::*;
use proptest::prelude::*;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::path::Path;

const REASON: &str = "refused, nobody is here to answer; write one plain command with full paths";

fn bash_event(command: &str) -> Value {
    json!({
        "session_id": "s-1", "permission_mode": "bypassPermissions",
        "hook_event_name": "PermissionRequest", "tool_name": "Bash",
        "tool_input": {"command": command},
    })
}

fn printed(input: impl Read) -> String {
    let mut out = Vec::new();
    answer(input, &mut out, |_| ()).unwrap();
    String::from_utf8(out).unwrap()
}

fn logged(label: Option<&str>, event: &Value) -> Value {
    let line = log_line(label, event);
    assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
    serde_json::from_str(&line).unwrap()
}

fn logged_command(command: &str) -> String {
    let line = logged(None, &bash_event(command));
    line["command"].as_str().unwrap().to_string()
}

#[test]
fn every_answer_is_the_refusal_or_nothing() {
    for a in [Answer::Deny, Answer::Nothing] {
        // No wildcard arm: a third variant does not compile here.
        match a {
            Answer::Deny => assert_eq!(
                serde_json::from_str::<Value>(a.text()).unwrap(),
                json!({"hookSpecificOutput": {
                    "hookEventName": "PermissionRequest",
                    "decision": {"behavior": "deny", "message": REASON},
                }})
            ),
            Answer::Nothing => assert_eq!(a.text(), ""),
        }
        assert!(!a.text().to_lowercase().contains("allow"));
    }
}

#[test]
fn a_bash_request_is_refused_in_the_main_session_and_in_an_agent() {
    let mut event = bash_event("touch /tmp/x");
    assert_eq!(printed(event.to_string().as_bytes()), Answer::Deny.text());
    event["agent_id"] = json!("a1");
    event["agent_type"] = json!("general-purpose");
    assert_eq!(printed(event.to_string().as_bytes()), Answer::Deny.text());
}

#[test]
fn another_tool_or_event_gets_no_answer() {
    for (key, value) in [
        ("tool_name", "AskUserQuestion"),
        ("tool_name", "Write"),
        ("tool_name", "bash"),
        ("hook_event_name", "PreToolUse"),
        ("hook_event_name", "Notification"),
    ] {
        let mut event = bash_event("ls");
        event[key] = json!(value);
        assert_eq!(printed(event.to_string().as_bytes()), "", "{key}={value}");
    }
}

/// A reader that always fails, chained after the bytes that arrive before the failure.
struct Broken;
impl Read for Broken {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("gone"))
    }
}

/// An event that is not ours: whole, it gets no answer.
const OTHER: &[u8] = br#"{"tool_name":"Write"}"#;
/// The size limit of the command, stated here again so that a changed limit is seen.
const LIMIT: usize = 4 * 1024 * 1024;

#[test]
fn an_unreadable_event_is_refused() {
    let whole = bash_event("ls").to_string();
    let deep = "[".repeat(100_000);
    let huge = bash_event(&"x".repeat(8 * 1024 * 1024)).to_string();
    let inputs: [&[u8]; 10] = [
        b"",
        b"\n",
        b"garbage",
        b"[]",
        b"{}",
        br#"{"hook_event_name":1,"tool_name":["Write"]}"#,
        b"\xff\xfe{\"tool_name\":\"Bash\"}",
        &whole.as_bytes()[..whole.len() - 1],
        deep.as_bytes(),
        huge.as_bytes(),
    ];
    for input in inputs {
        assert_eq!(printed(input), Answer::Deny.text());
    }
    assert_eq!(printed(io::repeat(b' ')), Answer::Deny.text(), "endless");
}

#[test]
fn an_event_that_was_not_read_to_its_end_is_refused() {
    assert_eq!(printed(OTHER), "", "whole");
    assert_eq!(printed(OTHER.chain(Broken)), Answer::Deny.text());
    assert_eq!(printed(b"{".as_slice().chain(Broken)), Answer::Deny.text());
}

#[test]
fn an_event_over_the_size_limit_is_refused() {
    let mut event = OTHER.to_vec();
    event.resize(OTHER.len() + LIMIT, b' ');
    event.extend(b"garbage");
    assert_eq!(printed(&event[..]), Answer::Deny.text());
    // Valid JSON, one byte too long.
    event.truncate(LIMIT + 1);
    assert_eq!(printed(&event[..]), Answer::Deny.text());
}

#[test]
fn an_event_of_exactly_the_size_limit_is_read() {
    let mut event = OTHER.to_vec();
    event.resize(LIMIT, b' ');
    assert_eq!(printed(&event[..]), "");
}

fn is_deny_or_nothing(input: &[u8]) -> bool {
    [Answer::Deny.text(), Answer::Nothing.text()].contains(&printed(input).as_str())
}

proptest! {
    #[test]
    fn no_input_gives_a_third_answer(
        raw in proptest::collection::vec(any::<u8>(), 0..200),
        event in "PermissionRequest|PreToolUse|allow|.{0,9}",
        tool in "Bash|AskUserQuestion|allow|.{0,9}",
        text in "allow|approve|.{0,99}",
    ) {
        prop_assert!(is_deny_or_nothing(&raw));
        let e = json!({
            "hook_event_name": event, "tool_name": tool, "tool_input": {"command": text},
            "decision": {"behavior": "allow"}, "permission_mode": text, "agent_id": text,
            "permission_suggestions": [{"behavior": "allow"}],
        });
        prop_assert!(is_deny_or_nothing(e.to_string().as_bytes()));
    }
}

/// Records what reached the reader of stdout, that is, what was flushed.
struct Pipe<'a> {
    pending: Vec<u8>,
    seen: &'a RefCell<Vec<u8>>,
}
impl Write for Pipe<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.seen.borrow_mut().append(&mut self.pending);
        Ok(())
    }
}

#[test]
fn the_refusal_is_flushed_before_the_log_runs() {
    let seen = RefCell::new(Vec::new());
    let mut out = Pipe {
        pending: Vec::new(),
        seen: &seen,
    };
    let mut runs = 0;
    answer(bash_event("ls").to_string().as_bytes(), &mut out, |_| {
        runs += 1;
        assert_eq!(seen.borrow().as_slice(), Answer::Deny.text().as_bytes());
    })
    .unwrap();
    assert_eq!(runs, 1);
}

#[test]
fn nothing_is_logged_when_nothing_is_refused() {
    let mut out = Vec::new();
    let event = json!({"tool_name": "Write"}).to_string();
    answer(event.as_bytes(), &mut out, |_| panic!("logged")).unwrap();
}

#[test]
fn a_refusal_that_cannot_be_printed_is_an_error() {
    let mut full: &mut [u8] = &mut [0; 4];
    let e = answer(&b"{}"[..], &mut full, |_| panic!("logged")).unwrap_err();
    assert!(e.to_string().contains("not printed"), "{e}");
    // Here the write succeeds and only the flush fails.
    let full: &mut [u8] = &mut [0; 4];
    let mut buffered = io::BufWriter::new(full);
    let e = answer(&b"{}"[..], &mut buffered, |_| panic!("logged")).unwrap_err();
    assert!(e.to_string().contains("not printed"), "{e}");
}

#[test]
fn the_log_line_names_the_session_and_the_agent() {
    let mut event = bash_event("ls /tmp");
    let line = logged(None, &event);
    assert_eq!(line["session"], "s-1");
    assert_eq!(line["agent"], "main");
    assert_eq!(line["command"], "ls ***");
    let ts = line["ts"].as_str().unwrap();
    assert!(ts.len() == 20 && ts.ends_with('Z'), "{ts}");
    event["agent_id"] = json!("a13a");
    let line = logged(Some("blue"), &event);
    assert_eq!(line["session"], "blue");
    assert_eq!(line["agent"], "a13a");
}

#[test]
fn an_unreadable_event_is_logged_as_unknown() {
    let line = logged(None, &Value::Null);
    for key in ["session", "agent", "command"] {
        assert_eq!(line[key], "unknown", "{key}");
    }
}

#[test]
fn every_logged_text_is_cut_at_80_characters() {
    let long = "\u{e9}-".repeat(90);
    let mut event = bash_event(&"/a".repeat(90));
    event["agent_id"] = json!(long);
    let line = logged(Some(&long), &event);
    for key in ["session", "agent", "command"] {
        assert_eq!(line[key].as_str().unwrap().chars().count(), 80, "{key}");
    }
}

#[test]
fn secrets_never_reach_the_log() {
    // S3cr is the start of every planted secret.
    for command in [
        "export TOKEN=S3cr",
        "DB_PASSWORD='S3cr two words S3cr' run",
        "SECRET_VALUE=S3cr run",
        "AWS_SECRET_ACCESS_KEY=S3cr aws s3 ls",
        "aws configure set aws_secret_access_key S3cr",
        "curl -H 'Authorization: Bearer S3cr' https://a.b",
        "curl -H \"X-Api-Key: S3cr\" https://a.b",
        "curl -d '{\"password\": \"S3cr\"}' https://a.b",
        "curl -d \"{\\\"password\\\": \\\"S3cr\\\"}\" https://a.b",
        "curl -u me:S3cr https://a.b",
        "curl --user me:S3cr https://a.b",
        "curl https://me:S3cr@a.b/x",
        "curl https://me:S3cr/S3cr@a.b/x",
        "git clone https://S3cr@a.b/x",
        "curl 'https://a.b/x?X-Amz-Signature=S3cr'",
        "tool --password S3cr",
        "tool --api-key S3cr",
        "tool --token\\\n S3cr",
        "mysql -uroot -pS3cr db",
        "docker login -u me -p S3cr",
        "sshpass -p S3cr ssh a.b",
        "redis-cli -a S3cr ping",
        "echo S3cr | docker login --password-stdin",
        "printf S3cr |\n gh auth login --with-token",
        "echo root:S3cr | chpasswd",
        "echo ghp_S3cr",
        "echo github_pat_S3cr",
        "echo sk-ant-S3cr",
        "echo xoxb-S3cr",
        "echo AKIAS3cr",
        "echo eyJS3cr",
        "echo '-----BEGIN OPENSSH PRIVATE KEY-----\nS3cr'",
        "curl https://hooks.slack.com/services/S3cr",
        "echo S3cr0123456789abcdef0123456789abcdef",
        "curl -su me:S3cr https://a.b",
        "curl -sSu me:S3cr https://a.b",
        "curl -fsSu me:S3cr https://a.b",
        "curl -sku me:S3cr https://a.b",
        "curl -u :S3cr https://a.b",
        "curl -u 'John Doe:S3cr' https://a.b",
        "curl 'https://a.b/x?access_token%3DS3cr'",
        "curl 'https://a.b/x?next=https%3A%2F%2Fme%3AS3cr%40h'",
        "export API_TOKEN+=S3cr",
        "TOKEN+=S3cr run",
        "DB_PW=S3cr run",
        "tool \"--password\" S3cr",
        "tool --apikey S3cr",
        "echo S3cr | gh secret set DEPLOY_TOKEN",
        "htpasswd /x me S3cr",
        "echo S3cr",
    ] {
        let shown = logged_command(command);
        assert!(!shown.contains("S3cr"), "{command:?} logged as {shown:?}");
        assert!(shown.ends_with("***"), "{command:?} logged as {shown:?}");
    }
    // A secret that starts before character 80 and ends after it.
    let crossing = format!(
        "echo {}/ S3cr0123456789abcdef0123456789abcdef",
        "a/".repeat(30)
    );
    assert!(crossing
        .chars()
        .take(80)
        .collect::<String>()
        .contains("S3cr"));
    assert!(!logged_command(&crossing).contains("S3cr"));
}

#[test]
fn the_log_holds_the_name_of_the_command_and_no_argument() {
    for (command, shown) in [
        ("ls", "ls"),
        (" ls \n", "ls"),
        ("cd\n/srv/x", "cd ***"),
        ("/usr/bin/git -C /srv/x log", "/usr/bin/git ***"),
        ("cargo-nextest_2.0 run", "cargo-nextest_2.0 ***"),
        ("curl -su me:S3cr https://a.b", "curl ***"),
        ("aws configure set aws_secret_access_key S3cr", "aws ***"),
        ("htpasswd /x me S3cr", "htpasswd ***"),
        ("TOKEN+=S3cr run", "***"),
        ("D=$(ls -d /srv/pics); rm -rf $D/*.png", "***"),
        ("ls;id", "***"),
        ("$(id)", "***"),
        ("'S3cr' x", "***"),
        ("-x y", "***"),
        ("\u{e9}cho x", "***"),
        ("ls\u{a0}S3cr", "***"),
        ("", "***"),
        (" \n", "***"),
    ] {
        assert_eq!(logged_command(command), shown, "{command:?}");
    }
}

fn cut(text: &str) -> String {
    text.chars().take(80).collect()
}

proptest! {
    #[test]
    fn the_log_holds_at_most_the_first_word(
        command in r"(?s).{0,99}|[A-Za-z0-9_./-]{1,99}|\s?[A-Za-z0-9_./=:$-]{1,99}\s(?s).{0,99}",
    ) {
        let word = command.split_whitespace().next().unwrap_or_default();
        let allowed = ["***".to_string(), cut(word), cut(&format!("{word} ***"))];
        let shown = logged_command(&command);
        prop_assert!(allowed.contains(&shown), "{command:?} logged as {shown:?}");
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "_./- *".contains(c);
        prop_assert!(shown.chars().all(is_plain) && !shown.starts_with('-'), "{shown:?}");
    }
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
#[test]
fn the_log_is_append_only_and_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("refusals.jsonl");
    append_line(&path, "one\n").unwrap();
    assert_eq!(mode(&path), 0o600);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    append_line(&path, "two\n").unwrap();
    assert_eq!(mode(&path), 0o600);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo\n");
}

#[cfg(unix)]
#[test]
fn a_log_that_is_not_a_regular_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target");
    std::fs::write(&target, "").unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    for path in [link.as_path(), dir.path(), Path::new("/dev/null")] {
        assert!(append_line(path, "x\n").is_err(), "{path:?}");
    }
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "");
}

#[cfg(target_os = "linux")]
#[test]
fn a_log_that_cannot_be_made_private_gets_no_line() {
    // A regular file whose mode the kernel does not let anyone change.
    let path = Path::new("/proc/self/comm");
    let before = std::fs::read_to_string(path).unwrap();
    let e = append_line(path, "x\n").unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(std::fs::read_to_string(path).unwrap(), before);
}

#[test]
fn a_refusal_is_logged_only_where_a_path_was_given() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("refusals.jsonl");
    let mut args = PermissionDenyArgs {
        log: None,
        label: Some("blue".into()),
    };
    log_refusal(&args, &bash_event("ls"));
    assert!(!path.exists());
    args.log = Some(path.clone());
    log_refusal(&args, &bash_event("ls"));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"session\":\"blue\""), "{text}");
    // Reported on stderr, never an error or a panic.
    args.log = Some(dir.path().join("missing/refusals.jsonl"));
    log_refusal(&args, &bash_event("ls"));
}
