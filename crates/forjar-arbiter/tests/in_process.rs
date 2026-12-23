//! `server::run` and the reader of GitHub inside the test's own process, with an invented `gh`
//! first on PATH. One test only: it sets PATH, which the whole process shares. Every name is
//! invented.

mod temp_folder;

use forjar_arbiter::assets::load;
use forjar_arbiter::feed::{parse, Fact, Reading};
use forjar_arbiter::github::{repo, Watch};
use forjar_arbiter::server::run;
use serde_json::json;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use temp_folder::Folder;

fn now() -> Option<u64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_secs())
}

/// A port that was free a moment ago: `run` prints the one it chose, where a test cannot read.
fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().expect("addr").port()
}

/// The body of the answer to GET `path`, asked until the board is there.
fn get(port: u16, path: &str) -> String {
    let start = Instant::now();
    let mut stream = loop {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(stream) => break stream,
            Err(e) => assert!(start.elapsed() < Duration::from_secs(5), "{e}"),
        }
        thread::sleep(Duration::from_millis(20));
    };
    let ask = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    stream.write_all(ask.as_bytes()).expect("send");
    let mut reply = String::new();
    stream.read_to_string(&mut reply).expect("reply");
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    let (_, body) = reply.split_once("\r\n\r\n").expect("head ends");
    body.to_string()
}

fn merged(port: u16) -> Fact {
    let feed = parse(&get(port, "/feed.json")).expect("our own parse");
    feed.facts["flow.demo-a.merged_60m"].clone()
}

/// An invented `gh`: one merge of now, or exit 4 once the file `fail` is there. Each call
/// adds a line to the file `asks`.
fn fake_gh(dir: &Path) {
    let node = r#"{"mergedAt":"$(date -u +%FT%TZ)","updatedAt":"$(date -u +%FT%TZ)"}"#;
    let answer = format!(r#"{{"data":{{"r0":{{"pullRequests":{{"nodes":[{node}]}}}}}}}}"#);
    let (asks, fail) = (dir.join("asks"), dir.join("fail"));
    let script = format!(
        "#!/bin/sh\necho asked >> '{}'\n[ -e '{}' ] && exit 4\ncat <<END\n{answer}\nEND\n",
        asks.display(),
        fail.display()
    );
    let gh = dir.join("gh");
    fs::write(&gh, script).expect("write");
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).expect("mode");
}

fn wait_for(what: &str, within: Duration, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < within, "{what}");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn run_serves_and_a_failed_query_leaves_the_old_count_and_its_time() {
    let dir = Folder::new("demo-in-process");
    fake_gh(&dir);
    let path = std::env::var("PATH").expect("PATH");
    std::env::set_var("PATH", format!("{}:{path}", dir.display()));

    // Without a state folder and with a page: the demo feed and the page.
    let page = dir.join("page");
    fs::create_dir(&page).expect("folder");
    fs::write(page.join("board.js"), "demo script").expect("write");
    fs::write(page.join("board_bg.wasm"), "demo module").expect("write");
    let assets = load(&page).expect("the page's files");
    let port = free_port();
    thread::spawn(move || run(port, Some(assets), None, Vec::new()));
    assert!(parse(&get(port, "/feed.json")).is_ok());
    assert_eq!(get(port, "/board.js"), "demo script");

    // With a state folder and a repository: the reader asks, and the feed holds its count.
    let repos = vec![repo("demo-org/demo-a").expect("a name")];
    let (port, state) = (free_port(), dir.to_path_buf());
    thread::spawn(move || run(port, None, Some(state), repos));
    let one = Reading::Measured(json!(1));
    wait_for("never counted", Duration::from_secs(10), || {
        merged(port).value == one
    });
    let first = merged(port);

    fs::write(dir.join("fail"), "").expect("write");
    let asks = dir.join("asks");
    let asked = || fs::read_to_string(&asks).map_or(0, |t| t.lines().count());
    wait_for("no second query", Duration::from_secs(45), || asked() >= 2);
    thread::sleep(Duration::from_secs(1));
    let after = merged(port);
    assert_eq!((after.value, after.measured_at), (one, first.measured_at));

    // Without a repository there is nothing to ask for and nothing to show.
    assert!(Watch::start(Vec::new(), now).facts(0).is_empty());
}
