//! The reader of the arbiter daemon's `runners.json`: what it measures, what it does not, and
//! that nothing of the file but four numbers and a time reaches the feed. Every name and
//! number here is invented.

mod temp_folder;

use forjar_arbiter::arbiter::{body, facts, MAX_STATE};
use forjar_arbiter::feed::{parse, state, Fact, Feed, Reading, State, SCHEMA};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use temp_folder::Folder;

const NOW: u64 = 1_700_000_600;
/// `as_of` of the good file, 600 s before [`NOW`].
const AS_OF: u64 = 1_700_000_000;
const NAMES: [&str; 4] = [
    "runners.busy",
    "runners.declared",
    "runners.online",
    "runners.queued",
];

/// A good file with a word planted wherever a file may hold a name.
fn good() -> Value {
    json!({
        "schema": "arbiter/latest-v1", "cmd": "planted-cmd", "as_of": "2023-11-14T22:13:20Z",
        "planted_key": "/planted/path",
        "entity": {
            "schema": "arbiter/runners-v1",
            "runners_busy": 3, "runners_online": 5, "runners_declared": 7,
            "unassigned_queued_jobs": 2,
            "pools": {
                "planted-host,planted-label": {"queued_jobs": 11, "repos": ["planted-org/planted-repo"]},
                "planted-pool": {"queued_jobs": 4, "note": "planted-note"}
            },
            "unmeasured": {"reason": "planted-reason"}
        }
    })
}

/// The four values in the order of [`NAMES`], `None` for not measured.
fn values(text: &str) -> [Option<u64>; 4] {
    let facts = facts(text, NOW);
    assert_eq!(facts.keys().collect::<Vec<_>>(), NAMES);
    NAMES.map(|n| match &facts[n].value {
        Reading::Measured(v) => Some(v.as_u64().expect("an integer")),
        Reading::NotMeasured => None,
    })
}

const ALL: [Option<u64>; 4] = [Some(3), Some(7), Some(5), Some(17)];
const NONE: [Option<u64>; 4] = [None; 4];

/// The good file with `pointer` set to `to`, or taken out when `to` is `None`.
fn planted(pointer: &str, to: Option<Value>) -> String {
    let mut file = good();
    let (parent, key) = pointer.rsplit_once('/').expect("a pointer");
    let map = file.pointer_mut(parent).and_then(Value::as_object_mut);
    let map = map.expect("an object");
    match to {
        Some(v) => map.insert(key.to_string(), v),
        None => map.remove(key),
    };
    file.to_string()
}

#[test]
fn a_good_file_gives_four_facts_dated_by_its_as_of() {
    let text = good().to_string();
    assert_eq!(values(&text), ALL);
    for fact in facts(&text, NOW).values() {
        let got = (fact.measured_at, fact.max_age_s, fact.source.as_str());
        assert_eq!(got, (AS_OF, 1800, "arbiter-runners"));
    }
}

#[test]
fn one_bad_count_spoils_only_its_own_fact() {
    let fields = ["runners_busy", "runners_declared", "runners_online"];
    let bad = [
        None,
        Some(Value::Null),
        Some(json!({"reason": "x"})),
        Some(json!(-1)),
        Some(json!(1.5)),
        Some(json!(3.0)),
        Some(json!("3")),
    ];
    for (at, field) in fields.iter().enumerate() {
        for to in &bad {
            let text = planted(&format!("/entity/{field}"), to.clone());
            let mut want = ALL;
            want[at] = None;
            assert_eq!(values(&text), want, "{field} {to:?}");
        }
    }
}

#[test]
fn queued_needs_every_pool_and_the_unassigned_number() {
    let mut want = ALL;
    want[3] = None;
    let cases = [
        ("/entity/unassigned_queued_jobs", None),
        (
            "/entity/unassigned_queued_jobs",
            Some(json!({"reason": "x"})),
        ),
        ("/entity/unassigned_queued_jobs", Some(json!(-2))),
        ("/entity/pools", None),
        ("/entity/pools", Some(Value::Null)),
        ("/entity/pools", Some(json!([1, 2]))),
        ("/entity/pools/planted-pool/queued_jobs", None),
        (
            "/entity/pools/planted-pool/queued_jobs",
            Some(json!({"reason": "x"})),
        ),
        ("/entity/pools/planted-pool/queued_jobs", Some(json!(0.5))),
        // The sum leaves the u64 range.
        (
            "/entity/pools/planted-pool/queued_jobs",
            Some(json!(u64::MAX)),
        ),
    ];
    for (pointer, to) in cases {
        assert_eq!(
            values(&planted(pointer, to.clone())),
            want,
            "{pointer} {to:?}"
        );
    }
    want[3] = Some(2);
    assert_eq!(values(&planted("/entity/pools", Some(json!({})))), want);
}

#[test]
fn a_bad_envelope_or_as_of_measures_nothing() {
    let cases = [
        planted("/schema", Some(json!("arbiter/latest-v2"))),
        planted("/schema", None),
        planted("/entity/schema", Some(json!("arbiter/runners-v2"))),
        planted("/entity/schema", None),
        planted("/entity", None),
        planted("/as_of", None),
        planted("/as_of", Some(json!(AS_OF))),
        String::new(),
        "[]".to_string(),
        good().to_string() + "x",
        good().to_string()[1..].to_string(),
    ];
    for text in cases {
        assert_eq!(values(&text), NONE, "{text}");
    }
}

/// The `measured_at` of the good file with this `as_of`; `None` when nothing is measured.
fn at(as_of: &str) -> Option<u64> {
    let text = planted("/as_of", Some(json!(as_of)));
    let fact = facts(&text, NOW)["runners.busy"].clone();
    match fact.value {
        Reading::Measured(_) => Some(fact.measured_at),
        Reading::NotMeasured => {
            assert_eq!((values(&text), fact.measured_at), (NONE, NOW), "{as_of}");
            None
        }
    }
}

#[test]
fn as_of_is_read_strictly_by_the_calendar() {
    let good = [
        ("1970-01-01T00:00:00Z", 0),
        ("2000-02-29T00:00:00Z", 951_782_400),
        ("2001-09-09T01:46:40Z", 1_000_000_000),
        ("2023-12-31T23:59:59Z", 1_704_067_199),
        ("2024-01-01T00:00:00Z", 1_704_067_200),
        ("2024-02-29T12:00:00Z", 1_709_208_000),
        ("2024-03-01T00:00:00Z", 1_709_251_200),
        ("2100-03-01T00:00:00Z", 4_107_542_400),
    ];
    for (text, want) in good {
        assert_eq!(at(text), Some(want), "{text}");
    }
    let bad = [
        "2023-02-29T00:00:00Z",
        "2100-02-29T00:00:00Z",
        "2024-02-30T00:00:00Z",
        "2023-04-31T00:00:00Z",
        "2023-01-32T00:00:00Z",
        "2023-01-00T00:00:00Z",
        "2023-00-10T00:00:00Z",
        "2023-13-01T00:00:00Z",
        "2023-11-14T24:00:00Z",
        "2023-11-14T23:60:00Z",
        "2023-11-14T23:59:60Z",
        "1969-12-31T23:59:59Z",
        "2023-11-14T22:13:20Z ",
        "2023-11-14T22:13:20Zx",
        "2023-11-14T22:13:20",
        "2023-11-14T22:13:20+00:00",
        "2023-11-14 22:13:20Z",
        "2023-11-14t22:13:20z",
        "2023-11-14T22:13:2\u{e9}",
        "+023-11-14T22:13:20Z",
    ];
    for text in bad {
        assert_eq!(at(text), None, "{text}");
    }
}

fn feed(facts: std::collections::BTreeMap<String, Fact>) -> Feed {
    Feed {
        schema: SCHEMA.to_string(),
        generated_at: NOW,
        facts,
    }
}

#[test]
fn a_time_after_now_is_left_to_the_age_rule() {
    let feed = feed(facts(
        &planted("/as_of", Some(json!("2030-01-01T00:00:00Z"))),
        NOW,
    ));
    assert_eq!(feed.facts.len(), NAMES.len());
    for fact in feed.facts.values() {
        assert_eq!(state(&feed, fact, NOW), State::Stale(None));
    }
}

/// A fresh, empty state folder whose path holds the planted word.
fn folder(name: &str) -> Folder {
    Folder::new(&format!("planted-{name}"))
}

/// The answer for `dir`, checked by our own parse, and its four values.
fn answer(dir: &std::path::Path) -> (String, Vec<Reading>) {
    let text = body(dir, NOW).expect("a body");
    let feed = parse(&text).expect("our own parse");
    assert_eq!(feed.generated_at, NOW);
    assert!(!text.contains("planted"), "{text}");
    let runners = NAMES.map(|n| feed.facts[n].value.clone());
    (text, runners.to_vec())
}

#[test]
fn the_file_is_read_each_time_and_nothing_old_is_kept() {
    let dir = folder("reads");
    let file = dir.join("runners.json");
    let none = vec![Reading::NotMeasured; 4];
    assert_eq!(answer(&dir).1, none, "no file");
    fs::write(&file, good().to_string()).expect("write");
    let measured = ALL.map(|v| Reading::Measured(json!(v.expect("all"))));
    assert_eq!(answer(&dir).1, measured);
    fs::write(&file, "{ half").expect("write");
    assert_eq!(answer(&dir).1, none, "turned bad");
    fs::remove_file(&file).expect("remove");
    fs::create_dir(&file).expect("a folder in its place");
    assert_eq!(answer(&dir).1, none, "not a regular file");
}

#[test]
fn a_file_over_one_mebibyte_is_not_read() {
    let dir = folder("size");
    let mut text = good().to_string();
    let room = usize::try_from(MAX_STATE).expect("fits") - text.len();
    text.push_str(&" ".repeat(room));
    fs::write(dir.join("runners.json"), &text).expect("write");
    assert_ne!(
        answer(&dir).1,
        vec![Reading::NotMeasured; 4],
        "at the limit"
    );
    text.push(' ');
    fs::write(dir.join("runners.json"), &text).expect("write");
    assert_eq!(
        answer(&dir).1,
        vec![Reading::NotMeasured; 4],
        "one byte over"
    );
}

/// A child process of this test, stopped when dropped.
struct Board(Child);

impl Drop for Board {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_command_serves_the_folder_of_the_state_files() {
    let dir = folder("served");
    fs::write(dir.join("runners.json"), good().to_string()).expect("write");
    let child = Command::new(env!("CARGO_BIN_EXE_forjar-arbiter"))
        .args(["board", "--arbiter-state"])
        .arg(&dir)
        .args(["--port", "0"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn");
    let mut board = Board(child);
    let out = board.0.stdout.take().expect("stdout");
    let mut line = String::new();
    BufReader::new(out).read_line(&mut line).expect("URL line");
    let authority = line
        .trim_end()
        .strip_prefix("http://")
        .and_then(|u| u.strip_suffix("/feed.json"))
        .expect("URL shape")
        .to_string();
    let get = || {
        let mut stream = TcpStream::connect(&authority).expect("connect");
        let request = format!("GET /feed.json HTTP/1.1\r\nHost: {authority}\r\n\r\n");
        stream.write_all(request.as_bytes()).expect("send");
        let mut reply = String::new();
        stream.read_to_string(&mut reply).expect("reply");
        let (head, body) = reply.split_once("\r\n\r\n").expect("head ends");
        assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
        parse(body).expect("our own parse")
    };
    assert_eq!(
        get().facts["runners.busy"].value,
        Reading::Measured(json!(3))
    );
    fs::remove_file(dir.join("runners.json")).expect("remove");
    assert_eq!(get().facts["runners.busy"].value, Reading::NotMeasured);
}

#[test]
fn exactly_one_source() {
    let cases: [(&[&str], &str); 6] = [
        (&["board"], "exactly one of"),
        (
            &["board", "--demo", "--arbiter-state", "d"],
            "unknown arguments",
        ),
        (
            &["board", "--arbiter-state", "d", "--demo"],
            "unknown arguments",
        ),
        (&["board", "--arbiter-state"], "exactly one of"),
        (&["board", "--arbiter-state", ""], "needs a folder"),
        (
            &["board", "--arbiter-state", "d", "--port", "80"],
            "bad port",
        ),
    ];
    for (args, said) in cases {
        let out = Command::new(env!("CARGO_BIN_EXE_forjar-arbiter"))
            .args(args)
            .output()
            .expect("run");
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {err}");
        assert!(err.contains(said), "{args:?}: {err}");
    }
}

#[test]
fn a_page_is_served_with_real_numbers() {
    // Not refused as arguments: the command goes on to read the page folder.
    let out = Command::new(env!("CARGO_BIN_EXE_forjar-arbiter"))
        .args(["board", "--arbiter-state", "d", "--page", "no-such-folder"])
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("cannot read the page"), "{err}");
}

/// What the command writes to stderr before it ends by itself.
fn refused(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_forjar-arbiter"))
        .args(args)
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(2), "{args:?}: {err}");
    err
}

#[test]
fn the_usage_line_says_what_the_state_folder_holds() {
    let err = refused(&[]);
    assert!(err.contains("usage:"), "{err}");
    assert!(err.contains("holds runners.json and prs.json"), "{err}");
}

#[test]
fn a_state_folder_that_looks_like_an_option_is_refused() {
    // The port is refused too, so that no case can start a server.
    for dir in ["--demo", "--port", "--x"] {
        let err = refused(&["board", "--arbiter-state", dir, "--port", "80"]);
        let want = format!("needs a folder, not {dir}; write ./{dir}");
        assert!(err.contains(&want), "{err}");
    }
}

/// Starts the board, waits for its address, stops it and gives what it wrote to stderr.
fn said_at_start(source: &[&str]) -> String {
    let child = Command::new(env!("CARGO_BIN_EXE_forjar-arbiter"))
        .arg("board")
        .args(source)
        .args(["--port", "0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let mut board = Board(child);
    let out = board.0.stdout.take().expect("stdout");
    let mut url = String::new();
    BufReader::new(out).read_line(&mut url).expect("URL line");
    assert!(url.starts_with("http://"), "it serves: {url:?}");
    let mut err = board.0.stderr.take().expect("stderr");
    drop(board);
    let mut said = String::new();
    err.read_to_string(&mut said).expect("stderr text");
    said
}

#[test]
fn a_state_file_that_cannot_be_read_is_named_at_the_start() {
    let dir = folder("named");
    let state = ["--arbiter-state", dir.to_str().expect("a UTF-8 path")];
    let said = said_at_start(&state);
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines.len(), 2, "{said}");
    for (line, name) in lines.iter().zip(["runners.json", "prs.json"]) {
        assert!(line.contains("cannot read"), "{line}");
        assert!(line.contains(name), "{line}");
        assert!(line.contains("No such file"), "{line}");
    }
    fs::write(dir.join("runners.json"), good().to_string()).expect("write");
    fs::write(dir.join("prs.json"), [0xff]).expect("write");
    let said = said_at_start(&state);
    assert_eq!(said.lines().count(), 1, "{said}");
    assert!(
        said.contains("prs.json") && said.contains("UTF-8"),
        "{said}"
    );
    fs::write(dir.join("prs.json"), "{}").expect("write");
    assert_eq!(said_at_start(&state), "");
    assert_eq!(said_at_start(&["--demo"]), "");
}

#[test]
fn the_folder_of_a_test_is_gone_when_the_test_ends() {
    let path = {
        let dir = folder("gone");
        fs::write(dir.join("runners.json"), "{}").expect("write");
        dir.to_path_buf()
    };
    assert!(!path.exists(), "{path:?} was left behind");
}
