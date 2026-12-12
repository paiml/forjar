//! `scripts/ratchets/comply-count.sh` refuses text it cannot read literally
//! (paiml/forjar#2019): a raw control byte inside a JSON string, and a bare word
//! that is not a JSON number, `true`, `false` or `null`. Before this, a raw tab
//! or line feed inside a string was read as though it were valid, and a bare
//! word beside a finding count was dropped without a word.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

const SCRIPT: &str = include_str!("../scripts/ratchets/comply-count.sh");

/// Runs the script for `id` in a temp repo root whose `pmat` prints `json`.
fn run(json: &str, id: &str) -> (i32, String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let ratchets = root.join("scripts/ratchets");
    std::fs::create_dir_all(&ratchets).expect("mkdir");
    std::fs::write(ratchets.join("comply-count.sh"), SCRIPT).expect("script");
    let shim = root.join("pmat");
    let body =
        "#!/usr/bin/env bash\n[ \"${1:-}\" = comply ] || exit 2\nprintf \"%s\" \"$COMPLY_JSON\"\n";
    std::fs::write(&shim, body).expect("shim");
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let host_path = std::env::var("PATH").unwrap_or_default();
    let out = Command::new("bash")
        .arg(ratchets.join("comply-count.sh"))
        .arg(id)
        .env("PATH", format!("{}:{host_path}", root.display()))
        .env("COMPLY_JSON", json)
        .env_remove("COMPLY_COUNT_ACTIVE")
        .output()
        .expect("run comply-count");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (
        out.status.code().unwrap_or(-1),
        text(&out.stdout),
        text(&out.stderr),
    )
}

/// Each row: a label and JSON holding one raw control byte inside a string.
/// A raw line feed is invalid JSON even between two words of a message.
const RAW_CONTROL_BYTE_IN_A_STRING: [(&str, &str); 5] = [
    ("line feed in a message", "{\"checks\":[{\"name\":\"CB-2110: x\",\"status\":\"fail\",\"message\":\"\n3 findings\"}]}"),
    ("line feed in another field", "{\"checks\":[{\"name\":\"CB-2110: x\",\"status\":\"fail\",\"detail\":\"a\nb\",\"message\":\"3 findings\"}]}"),
    ("tab in a message", "{\"checks\":[{\"name\":\"CB-2110: x\",\"status\":\"fail\",\"message\":\"\t3 findings\"}]}"),
    ("carriage return in a message", "{\"checks\":[{\"name\":\"CB-2110: x\",\"status\":\"fail\",\"message\":\"\r3 findings\"}]}"),
    ("0x01 in a message", "{\"checks\":[{\"name\":\"CB-2110: x\",\"status\":\"fail\",\"message\":\"\u{1}3 findings\"}]}"),
];

#[test]
fn a_raw_control_byte_inside_a_string_is_refused() {
    for (label, json) in RAW_CONTROL_BYTE_IN_A_STRING {
        let (code, out, err) = run(json, "CB-2110");
        assert_eq!((code, out.as_str()), (1, ""), "{label}: stderr: {err}");
        assert!(err.contains("control byte"), "{label}: stderr: {err}");
    }
}

/// Each row: a label and JSON holding a raw vertical tab or form feed outside any
/// string. Whitespace is tab, line feed and carriage return only, so these bytes
/// are refused rather than dropped as whitespace.
const CONTROL_BYTE_OUTSIDE_A_STRING: [(&str, &str); 6] = [
    ("0x0b after the closing brace", "{\"checks\":[{\"name\":\"CB-2110: x\",\"status\":\"fail\",\"message\":\"3 findings\"}]}\u{b}"),
    ("0x0c after the closing brace", "{\"checks\":[{\"name\":\"CB-2110: x\",\"status\":\"fail\",\"message\":\"3 findings\"}]}\u{c}"),
    ("0x0b before the first key", "{\u{b}\"checks\":[{\"name\":\"CB-2110: x\",\"status\":\"fail\",\"message\":\"3 findings\"}]}"),
    ("0x0c before the first key", "{\u{c}\"checks\":[{\"name\":\"CB-2110: x\",\"status\":\"fail\",\"message\":\"3 findings\"}]}"),
    ("0x0b between two members", "{\"checks\":[{\"name\":\"CB-2110: x\",\"status\":\"fail\",\u{b}\"message\":\"3 findings\"}]}"),
    ("0x0c between two members", "{\"checks\":[{\"name\":\"CB-2110: x\",\"status\":\"fail\",\u{c}\"message\":\"3 findings\"}]}"),
];

#[test]
fn a_vertical_tab_or_form_feed_outside_a_string_is_refused() {
    for (label, json) in CONTROL_BYTE_OUTSIDE_A_STRING {
        let (code, out, err) = run(json, "CB-2110");
        assert_eq!((code, out.as_str()), (1, ""), "{label}: stderr: {err}");
        assert!(err.contains("control byte"), "{label}: stderr: {err}");
    }
}

/// Each row: a label and JSON holding a bare word a strict parser refuses.
const BARE_WORD: [(&str, &str); 3] = [
    (
        "in the matched check",
        r#"{"checks":[{"name":"CB-2110: x","status":"fail","message":"3 findings","extra":bare}]}"#,
    ),
    (
        "outside any check",
        r#"{"checks":[{"name":"CB-2110: x","status":"fail","message":"3 findings"}],"generated":now}"#,
    ),
    (
        "as a status",
        r#"{"checks":[{"name":"CB-2110: x","status":fail,"message":"3 findings"}]}"#,
    ),
];

#[test]
fn a_bare_word_is_refused_wherever_it_sits() {
    for (label, json) in BARE_WORD {
        let (code, out, err) = run(json, "CB-2110");
        assert_eq!((code, out.as_str()), (1, ""), "{label}: stderr: {err}");
        assert!(err.contains("bare word"), "{label}: stderr: {err}");
    }
}

#[test]
fn json_numbers_and_literals_are_not_bare_words() {
    let json = r#"{"checks":[{"name":"CB-2110: x","status":"fail","count":-1.5e2,"ok":true,"none":null,"message":"3 findings"}],"n":0}"#;
    let (code, out, err) = run(json, "CB-2110");
    assert_eq!((code, out.as_str()), (0, "3\n"), "stderr: {err}");
}

#[test]
fn valid_json_with_crlf_and_tabs_between_tokens_still_reads() {
    let json = "{\r\n\t\"checks\": [\r\n\t\t{\r\n\t\t\t\"name\": \"CB-2110: x\",\r\n\t\t\t\"status\": \"fail\",\r\n\t\t\t\"message\": \"3 findings\"\r\n\t\t}\r\n\t]\r\n}\r\n";
    let (code, out, err) = run(json, "CB-2110");
    assert_eq!((code, out.as_str()), (0, "3\n"), "stderr: {err}");
}
