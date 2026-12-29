//! #2220: Gate C's MCP reader must see every reply line the server wrote.
#![cfg(unix)]
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

const REPLY: &str =
    r#"{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"{\"valid\": true}"}]}}"#;
const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"result":{}}"#;

fn script() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/dogfood/surface.sh");
    fs::read_to_string(path).expect("surface.sh")
}

/// Run the gate's own parity program against a stand-in binary whose `mcp` arm is `mcp`.
/// It reads the two requests first: one that exits before they are written breaks the pipe (#2578).
fn parity(mcp: &str) -> String {
    parity_of(&script(), mcp)
}

fn parity_of(script: &str, mcp: &str) -> String {
    let (_, rest) = script
        .split_once("python3 - \"$BIN\" \"$FIXTURE\" <<'PY'\n")
        .expect("parity heredoc");
    let (program, _) = rest.split_once("\nPY\n").expect("heredoc end");
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("fake-forjar");
    let body = format!(
        "#!/usr/bin/env bash\ncase \"$1\" in\nvalidate) echo 'OK: valid' ;;\n\
         verb) echo '{{\"valid\": true}}' ;;\nmcp) read -r _; read -r _; {mcp} ;;\nesac\n"
    );
    fs::write(&bin, body).expect("write stand-in");
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).expect("chmod");
    let file = dir.path().join("parity.py");
    fs::write(&file, program).expect("write program");
    let out = Command::new("python3")
        .arg("-I")
        .arg(&file)
        .arg(&bin)
        .arg("fixture.yaml")
        .output()
        .expect("python3");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn two_replies_in_one_write_are_both_read() {
    let mcp = format!("printf '%s\\n%s\\n' '{INIT}' '{REPLY}'; exec sleep 20");
    assert_eq!(parity(&mcp), "AGREE");
}

#[test]
fn a_last_reply_without_a_newline_is_read_at_eof() {
    let mcp = format!("printf '%s\\n%s' '{INIT}' '{REPLY}'");
    assert_eq!(parity(&mcp), "AGREE");
}

#[test]
fn a_server_that_exits_without_the_reply_still_disagrees() {
    let mcp = format!("printf '%s\\n' '{INIT}'");
    assert!(parity(&mcp).starts_with("DISAGREE"));
}

/// The case above must be able to fail: with the EOF flush removed (the reader
/// this replaced), the unterminated reply stays in the buffer.
#[test]
fn a_reader_without_the_eof_flush_loses_the_unterminated_reply() {
    let flush =
        "*lines, pending = (pending + chunk).split(b\"\\n\") if chunk else (pending, b\"\")";
    let script = script();
    assert_eq!(
        script.matches(flush).count(),
        2,
        "both readers flush at EOF"
    );
    let dropping = script.replace(flush, "*lines, pending = (pending + chunk).split(b\"\\n\")");
    let mcp = format!("printf '%s\\n%s' '{INIT}' '{REPLY}'");
    assert!(parity_of(&dropping, &mcp).starts_with("DISAGREE"));
}
