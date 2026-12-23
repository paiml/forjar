//! The page's files: what is read, what is refused, and what the command says about them.

use forjar_arbiter::assets::{load, read_bounded, MAX_SCRIPT, MAX_WASM};
#[cfg(unix)]
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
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
    ] {
        let (code, _, err) = finish(args);
        assert_eq!(code, Some(2), "{args:?}: {err}");
    }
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

/// The status line of one GET.
fn status_of(addr: SocketAddr, path: &str) -> String {
    let mut s = TcpStream::connect(addr).expect("connect");
    s.set_read_timeout(Some(PATIENCE)).expect("timeout");
    let raw = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\n\r\n");
    s.write_all(raw.as_bytes()).expect("write");
    let _ = s.shutdown(Shutdown::Write);
    let mut out = String::new();
    s.read_to_string(&mut out).expect("read");
    out.lines().next().unwrap_or_default().to_string()
}

#[test]
fn the_command_reads_the_folder_and_serves_no_page_yet() {
    let dir = folder("page-read");
    let dir = dir.to_str().expect("utf-8 path");
    let mut board = spawn(&["board", "--demo", "--port", "0", "--page", dir]);
    let out = board.0.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(out).read_line(&mut line);
        let _ = tx.send(line);
    });
    let line = rx.recv_timeout(PATIENCE).expect("start line");
    let note = format!(
        " (page files read: board.js {} bytes, board_bg.wasm {} bytes; not served yet)",
        SCRIPT.len(),
        WASM.len()
    );
    let addr: SocketAddr = line
        .trim_end()
        .strip_suffix(&note)
        .and_then(|url| url.strip_prefix("http://"))
        .and_then(|url| url.strip_suffix("/feed.json"))
        .unwrap_or_else(|| panic!("start line: {line}"))
        .parse()
        .expect("address");
    for path in ["/", "/board.js", "/board_bg.wasm"] {
        assert_eq!(status_of(addr, path), "HTTP/1.1 404 Not Found", "{path}");
    }
    assert_eq!(status_of(addr, "/feed.json"), "HTTP/1.1 200 OK");
}
