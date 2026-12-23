//! The page's files: which paths serve them, with which headers, and what the page may run.

use forjar_arbiter::assets::{load, read_bounded, Assets, CSP, HTML, LOADER, MAX_SCRIPT, MAX_WASM};
use forjar_arbiter::conn::handle_with;
use forjar_arbiter::serve::{route, Status};
use forjar_arbiter::server::LIMITS;
#[cfg(unix)]
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(10);
const SCRIPT: &[u8] = b"export default function init() {}\n";
/// Holds bytes that are not UTF-8, so a reply that passes through text shows.
const WASM: &[u8] = &[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0xff, 0xfe];
const FILES: [(&str, Status); 3] = [
    ("/", Status::Page),
    ("/board.js", Status::Script),
    ("/board_bg.wasm", Status::Wasm),
];

#[test]
fn only_the_four_paths_are_routed() {
    let host = Some("127.0.0.1:8787");
    assert_eq!(route("GET", "/feed.json", host, 8787), Status::Ok);
    for (path, want) in FILES {
        assert_eq!(route("GET", path, host, 8787), want, "{path}");
        assert_eq!(
            route("GET", path, Some("localhost:8787"), 8787),
            want,
            "{path}"
        );
        for bad in [None, Some("evil.example:8787"), Some("127.0.0.1:9999")] {
            assert_eq!(route("GET", path, bad, 8787), Status::Forbidden, "{path}");
            assert_eq!(route("POST", path, bad, 8787), Status::Forbidden, "{path}");
        }
        for method in ["HEAD", "POST", "PUT", "DELETE", "OPTIONS", "get"] {
            let got = route(method, path, host, 8787);
            assert_eq!(got, Status::MethodNotAllowed, "{method} {path}");
        }
    }
    let near = [
        "",
        "//",
        "/index.html",
        "/?",
        "/#",
        "/board",
        "/Board.js",
        "/board.js?v=1",
        "/board.js/",
        "//board.js",
        "/./board.js",
        "/../board.js",
        "/board%2ejs",
        "/board.wasm",
        "/board_bg.wasm.map",
        "/feed.json/",
        "/favicon.ico",
        "/snippets/a.js",
        "http://127.0.0.1:8787/",
    ];
    for path in near {
        assert_eq!(route("GET", path, host, 8787), Status::NotFound, "{path:?}");
    }
}

fn now_ok() -> Option<u64> {
    Some(1000)
}

fn body_ok(_: u64) -> Option<String> {
    Some("{}".to_string())
}

/// One request on one connection, served with or without the page's files.
fn ask(with_files: bool, method: &str, path: &str) -> (String, Vec<u8>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let worker = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let files = Assets {
            script: SCRIPT.to_vec(),
            wasm: WASM.to_vec(),
        };
        let files = with_files.then_some(&files);
        handle_with(stream, Duration::from_secs(2), now_ok, body_ok, files);
    });
    let reply = fetch(addr, method, path);
    worker.join().expect("handle");
    reply
}

/// The reply's head as text and its body as bytes.
fn fetch(addr: SocketAddr, method: &str, path: &str) -> (String, Vec<u8>) {
    let mut s = TcpStream::connect(addr).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let raw = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\n\r\n");
    s.write_all(raw.as_bytes()).expect("write");
    let _ = s.shutdown(Shutdown::Write);
    let mut out = Vec::new();
    s.read_to_end(&mut out).expect("read");
    let at = out
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("head ends");
    let head = String::from_utf8(out[..at].to_vec()).expect("head is text");
    (head, out[at + 4..].to_vec())
}

fn has_line(head: &str, line: &str) -> bool {
    head.split("\r\n").any(|l| l == line)
}

#[test]
fn each_file_is_served_with_its_type_and_exact_bytes() {
    let cases: [(&str, &str, &[u8]); 3] = [
        ("/", "text/html; charset=utf-8", HTML.as_bytes()),
        ("/board.js", "text/javascript; charset=utf-8", SCRIPT),
        ("/board_bg.wasm", "application/wasm", WASM),
    ];
    for (path, kind, want) in cases {
        let (head, body) = ask(true, "GET", path);
        assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
        assert!(has_line(&head, &format!("Content-Type: {kind}")), "{head}");
        assert!(
            has_line(&head, &format!("Content-Length: {}", want.len())),
            "{head}"
        );
        assert!(has_line(&head, "Cache-Control: no-store"), "{head}");
        assert!(has_line(&head, "X-Content-Type-Options: nosniff"), "{head}");
        assert!(has_line(&head, "Connection: close"), "{head}");
        assert!(!head.to_ascii_lowercase().contains("access-control-"));
        assert_eq!(body, want, "{path}");
    }
}

/// Larger than the socket buffers, so the write is still under way while the client waits.
#[test]
fn a_large_wasm_reaches_a_slow_client_whole() {
    // Counting words: no stretch repeats, so a lost or doubled piece shows.
    let wasm: Vec<u8> = (0..2u32 << 20).flat_map(u32::to_le_bytes).collect();
    assert!(wasm.len() as u64 <= MAX_WASM);
    let files = Assets {
        script: SCRIPT.to_vec(),
        wasm: wasm.clone(),
    };
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let worker = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        handle_with(stream, PATIENCE, now_ok, body_ok, Some(&files));
    });
    let mut s = TcpStream::connect(addr).expect("connect");
    s.set_read_timeout(Some(PATIENCE)).expect("timeout");
    let raw = format!("GET /board_bg.wasm HTTP/1.1\r\nHost: {addr}\r\n\r\n");
    s.write_all(raw.as_bytes()).expect("write");
    let _ = s.shutdown(Shutdown::Write);
    thread::sleep(Duration::from_secs(1));
    let mut out = Vec::new();
    s.read_to_end(&mut out).expect("read");
    worker.join().expect("handle");
    let at = out.windows(4).position(|w| w == b"\r\n\r\n");
    let body = &out[at.expect("head ends") + 4..];
    assert_eq!(body.len(), wasm.len());
    assert!(body == wasm, "the body differs from the file");
}

#[test]
fn without_a_page_folder_the_three_paths_stay_404() {
    for (path, _) in FILES {
        let (head, body) = ask(false, "GET", path);
        assert!(head.starts_with("HTTP/1.1 404 Not Found"), "{path}: {head}");
        assert_eq!(body, b"not found\n");
    }
    let (head, _) = ask(false, "GET", "/feed.json");
    assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
}

#[test]
fn a_write_verb_on_a_file_path_gets_405() {
    for (path, _) in FILES {
        let (head, body) = ask(true, "POST", path);
        assert!(head.starts_with("HTTP/1.1 405"), "{path}: {head}");
        assert_eq!(body, b"method not allowed\n");
        let (head, body) = ask(true, "HEAD", path);
        assert!(head.starts_with("HTTP/1.1 405"), "{path}: {head}");
        assert!(body.is_empty(), "{body:?}");
    }
}

#[test]
fn the_page_reply_carries_the_content_security_policy() {
    let (head, _) = ask(true, "GET", "/");
    assert!(
        has_line(&head, &format!("Content-Security-Policy: {CSP}")),
        "{head}"
    );
}

/// The one script text the page may hold: import the generated module and call its `init`.
const OUR_SCRIPT: &str = "import init from \"./board.js\"; init();";

/// What is wrong with `html` as the board's page; `None` when it may be served.
fn fault(html: &str) -> Option<&'static str> {
    let lower = html.to_ascii_lowercase();
    let ours = format!("<script type=\"module\">{OUR_SCRIPT}</script>");
    // HTML also allows a form feed between attributes, and space around '='.
    let joined = lower
        .replace('\u{c}', " ")
        .split('=')
        .map(str::trim_ascii)
        .collect::<Vec<_>>()
        .join("=");
    let handler = joined
        .split([' ', '\t', '\r', '\n', '/', '"', '\''])
        .any(|w| {
            w.split_once('=')
                .is_some_and(|(name, _)| name.starts_with("on"))
        });
    if lower.matches("<script").count() != 1 || !html.contains(&ours) {
        Some("another script")
    } else if handler || lower.contains("javascript:") {
        Some("script in an attribute")
    } else if ["<iframe", "<object", "<embed", "<audio", "<video", "http"]
        .iter()
        .any(|w| lower.contains(w))
    {
        Some("another source")
    } else {
        None
    }
}

#[test]
fn the_page_has_our_loader_and_no_other_script() {
    assert_eq!(fault(HTML), None, "{HTML}");
    assert!(HTML.contains("<canvas id=\"board\""), "{HTML}");
    let icon = "<link rel=\"icon\" href=\"data:,\">";
    assert!(HTML.contains(icon), "{HTML}");
    assert_eq!(HTML.matches("<link").count(), 1, "{HTML}");
}

#[test]
fn planted_scripts_are_found() {
    let planted = [
        "<script>alert(1)</script>",
        "<SCRIPT src=\"/x.js\"></SCRIPT>",
        "<body onload=\"go()\">",
        "<img src=x onerror=go()>",
        "<svg/onload=go()>",
        "<body onload = \"go()\">",
        "<body onload\n=\"go()\">",
        "<img src=x\u{c}onerror=go()>",
        "<a href=\"javascript:go()\">x</a>",
        "<iframe src=\"/x\"></iframe>",
        "<audio autoplay></audio>",
        "<link rel=\"stylesheet\" href=\"https://evil.example/a.css\">",
    ];
    for extra in planted {
        assert!(fault(&format!("{HTML}{extra}")).is_some(), "{extra}");
    }
    for other in ["init(); go();", "init().then(w => w.main(0, 0));", "init()"] {
        let changed = HTML.replace("init();", other);
        assert_ne!(changed, HTML, "{other}");
        assert!(fault(&changed).is_some(), "{changed}");
    }
}

/// The bytes of standard base64.
fn unbase64(text: &str) -> Vec<u8> {
    const SET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut bits, mut held, mut out) = (0u32, 0u32, Vec::new());
    for c in text.bytes().filter(|&c| c != b'=') {
        let v = SET.iter().position(|&s| s == c).expect("base64");
        bits = (bits << 6) | u32::try_from(v).expect("six bits");
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    out
}

/// The hash is written by hand in the source, so it is computed here from the served page.
#[test]
fn the_policy_hash_is_that_of_the_loader() {
    let (head, body) = ask(true, "GET", "/");
    let page = String::from_utf8(body).expect("text");
    let loader = page
        .split_once("<script type=\"module\">")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .expect("the page has its loader")
        .0;
    assert_eq!(loader, OUR_SCRIPT);
    assert_eq!(LOADER, OUR_SCRIPT);
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("sha256sum runs");
    let mut pipe = child.stdin.take().expect("stdin");
    pipe.write_all(loader.as_bytes()).expect("write");
    drop(pipe);
    let out = child.wait_with_output().expect("sha256sum ends");
    let hex = String::from_utf8(out.stdout).expect("text");
    let want: Vec<u8> = (0..32)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex"))
        .collect();
    let hash = head
        .split_once("'sha256-")
        .and_then(|(_, rest)| rest.split_once('\''))
        .expect("the policy names a hash")
        .0;
    assert_eq!(unbase64(hash), want);
}

#[test]
fn the_policy_allows_our_script_and_wasm_only() {
    let parts: Vec<&str> = CSP.split("; ").collect();
    assert!(parts.contains(&"default-src 'none'"), "{CSP}");
    assert!(parts.contains(&"connect-src 'self'"), "{CSP}");
    assert!(parts.contains(&"base-uri 'none'"), "{CSP}");
    assert!(parts.contains(&"form-action 'none'"), "{CSP}");
    assert!(parts.contains(&"frame-ancestors 'none'"), "{CSP}");
    assert!(parts.contains(&"img-src data:"), "{CSP}");
    assert_eq!(CSP.matches("data:").count(), 1, "{CSP}");
    assert_eq!(parts.len(), 7, "{CSP}");
    let script = parts
        .iter()
        .find_map(|p| p.strip_prefix("script-src "))
        .expect("script-src");
    let sources: Vec<&str> = script.split(' ').collect();
    assert_eq!(sources.len(), 3, "{script}");
    assert!(sources.contains(&"'self'"), "{script}");
    assert!(sources.contains(&"'wasm-unsafe-eval'"), "{script}");
    assert!(sources[1].starts_with("'sha256-"), "{script}");
}

/// A fresh folder holding the two files.
fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("folder");
    fs::write(dir.join("board.js"), SCRIPT).expect("script");
    fs::write(dir.join("board_bg.wasm"), WASM).expect("wasm");
    dir
}

fn refusal(dir: &Path) -> String {
    load(dir).expect_err("must be refused").to_string()
}

#[test]
fn both_files_are_read_once_whole() {
    let dir = folder("page-ok");
    let files = load(&dir).expect("load");
    fs::write(dir.join("board.js"), b"changed").expect("rewrite");
    assert_eq!(files.script, SCRIPT);
    assert_eq!(files.wasm, WASM);
}

#[test]
fn a_missing_empty_or_odd_file_is_refused_by_name() {
    for name in ["board.js", "board_bg.wasm"] {
        let dir = folder("page-bad");
        fs::remove_file(dir.join(name)).expect("remove");
        assert!(refusal(&dir).contains(name), "{}", refusal(&dir));
        fs::create_dir(dir.join(name)).expect("folder in its place");
        assert!(refusal(&dir).contains("not a file"), "{}", refusal(&dir));
        fs::remove_dir(dir.join(name)).expect("remove");
        fs::write(dir.join(name), b"").expect("empty");
        assert!(refusal(&dir).contains("empty"), "{}", refusal(&dir));
    }
}

#[test]
fn a_file_at_the_limit_loads_and_one_byte_more_is_refused() {
    for (name, max) in [("board.js", MAX_SCRIPT), ("board_bg.wasm", MAX_WASM)] {
        let dir = folder("page-big");
        let file = File::create(dir.join(name)).expect("create");
        file.set_len(max).expect("grow");
        assert!(load(&dir).is_ok(), "{name} at the limit");
        file.set_len(max + 1).expect("grow");
        let said = refusal(&dir);
        assert!(said.contains(name) && said.contains("over"), "{said}");
    }
    // The message is the same without a bound, so what is read is measured.
    let long = io::repeat(7).take(1 << 20);
    assert_eq!(read_bounded(long, 10).expect("read").len(), 11);
    let all = read_bounded(&b"abc"[..], u64::MAX).expect("read");
    assert_eq!(all, b"abc");
}

/// A child process of this test, stopped when dropped.
struct Board(Child);

impl Drop for Board {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn(args: &[&str]) -> Board {
    let child = Command::new(env!("CARGO_BIN_EXE_forjar-arbiter"))
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    Board(child)
}

#[test]
fn the_command_serves_the_folder_it_is_given() {
    let dir = folder("page-served");
    let dir = dir.to_str().expect("utf-8 path");
    let mut board = spawn(&["board", "--demo", "--port", "0", "--page", dir]);
    let out = board.0.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut out = BufReader::new(out);
        for _ in 0..2 {
            let mut line = String::new();
            let _ = out.read_line(&mut line);
            let _ = tx.send(line);
        }
    });
    let line = rx.recv_timeout(PATIENCE).expect("URL line");
    let addr: SocketAddr = line
        .trim_end()
        .strip_prefix("http://")
        .and_then(|u| u.strip_suffix("/feed.json"))
        .expect("URL shape")
        .parse()
        .expect("address");
    let page = rx.recv_timeout(PATIENCE).expect("page line");
    assert_eq!(page, format!("http://{addr}/\n"));
    assert_eq!(fetch(addr, "GET", "/").1, HTML.as_bytes());
    assert_eq!(fetch(addr, "GET", "/board.js").1, SCRIPT);
    assert_eq!(fetch(addr, "GET", "/board_bg.wasm").1, WASM);
    assert!(fetch(addr, "GET", "/feed.json")
        .0
        .starts_with("HTTP/1.1 200 OK"));
}

/// Exit code, stdout and stderr of a run that must end by itself.
fn finish(args: &[&str]) -> (Option<i32>, String, String) {
    let mut board = spawn(args);
    let until = Instant::now() + PATIENCE;
    let status = loop {
        if let Some(status) = board.0.try_wait().expect("try_wait") {
            break status;
        }
        assert!(Instant::now() < until, "{args:?} did not exit");
        thread::sleep(Duration::from_millis(10));
    };
    let (mut out, mut err) = (String::new(), String::new());
    let mut pipe = board.0.stdout.take().expect("stdout");
    pipe.read_to_string(&mut out).expect("read stdout");
    let mut pipe = board.0.stderr.take().expect("stderr");
    pipe.read_to_string(&mut err).expect("read stderr");
    (status.code(), out, err)
}

#[test]
fn a_bad_page_folder_ends_the_command_before_it_serves() {
    let dir = folder("page-half");
    fs::remove_file(dir.join("board_bg.wasm")).expect("remove");
    let dir = dir.to_str().expect("utf-8 path");
    let (code, out, err) = finish(&["board", "--demo", "--port", "0", "--page", dir]);
    assert_eq!(code, Some(1), "{err}");
    assert!(out.is_empty(), "{out}");
    assert!(err.contains("board_bg.wasm"), "{err}");
    for args in [
        &["board", "--demo", "--page"][..],
        &["board", "--demo", "--page", dir, "--page", dir][..],
        // An empty DIR, as from an unset variable, would read the current folder.
        &["board", "--demo", "--port", "0", "--page", ""][..],
    ] {
        let (code, _, err) = finish(args);
        assert_eq!(code, Some(2), "{args:?}: {err}");
    }
}

#[test]
fn the_board_has_sixteen_places_of_two_seconds() {
    assert_eq!(LIMITS.max_conns, 16);
    assert_eq!(LIMITS.deadline, Duration::from_secs(2));
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_not_utf8_gives_the_usage_line() {
    let odd = OsString::from_vec(vec![b'-', 0xff]);
    let out = Command::new(env!("CARGO_BIN_EXE_forjar-arbiter"))
        .args([OsString::from("board"), odd])
        .output()
        .expect("run");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(err.contains("usage: forjar-arbiter board"), "{err}");
}
