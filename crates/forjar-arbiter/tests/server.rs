//! Socket tests for the accept loop and the `board` command. Port 0 everywhere.
//! What one connection does is proved in `tests/conn.rs`.

use forjar_arbiter::feed::{parse, DEMO};
use forjar_arbiter::server::{accept_once, announce, bind, serve_with, Limits};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const FAST: Limits = Limits {
    deadline: Duration::from_millis(150),
    max_conns: 1,
    backoff: Duration::from_millis(50),
};
const PATIENCE: Duration = Duration::from_secs(10);

fn now_ok() -> Option<u64> {
    Some(1000)
}

fn body_ok(now: u64) -> Option<String> {
    forjar_arbiter::serve::demo_body(DEMO, now)
}

fn boom(_: u64) -> Option<String> {
    panic!("handler failure under test")
}

fn start(limits: Limits, body: fn(u64) -> Option<String>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || serve_with(listener, limits, now_ok, body));
    addr
}

fn connect(addr: SocketAddr) -> TcpStream {
    let s = TcpStream::connect(addr).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    s
}

fn read_all(mut s: TcpStream) -> String {
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    String::from_utf8_lossy(&out).into_owned()
}

fn get(addr: SocketAddr, raw: &[u8]) -> String {
    let mut s = connect(addr);
    let _ = s.write_all(raw);
    let _ = s.shutdown(Shutdown::Write);
    read_all(s)
}

fn ok_get(host: &str) -> Vec<u8> {
    format!("GET /feed.json HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes()
}

/// Asks until the reply starts with `line` or `within` has passed.
fn get_until(addr: SocketAddr, raw: &[u8], line: &str, within: Duration) -> String {
    let until = Instant::now() + within;
    loop {
        let reply = get(addr, raw);
        if reply.starts_with(line) || Instant::now() >= until {
            return reply;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn full_board_refuses_with_503_without_waiting_for_the_client() {
    let limits = Limits {
        deadline: Duration::from_secs(5),
        ..FAST
    };
    let addr = start(limits, body_ok);
    let _held = connect(addr);
    let started = Instant::now();
    // This client sends nothing and does not close, so a refusal that waits for it shows.
    let reply = read_all(connect(addr));
    let took = started.elapsed();
    assert!(reply.starts_with("HTTP/1.1 503"), "{reply}");
    assert!(took < Duration::from_secs(1), "refusal waited {took:?}");
    let (head, body) = reply.split_once("\r\n\r\n").expect("head ends");
    let lower = head.to_ascii_lowercase();
    assert!(
        lower.contains(&format!("content-length: {}", body.len())),
        "{head}"
    );
    assert!(lower.contains("connection: close"), "{head}");
    assert!(lower.contains("cache-control: no-store"), "{head}");
    assert!(lower.contains("x-content-type-options: nosniff"), "{head}");
    assert!(!lower.contains("access-control-"), "{head}");
}

#[test]
fn slot_comes_back_when_a_handler_panics() {
    let addr = start(FAST, boom);
    let host = format!("127.0.0.1:{}", addr.port());
    let first = get(addr, &ok_get(&host));
    assert!(first.is_empty(), "{first}");
    let second = get_until(addr, &ok_get("evil.example"), "HTTP/1.1 403", PATIENCE);
    assert!(
        second.starts_with("HTTP/1.1 403"),
        "slot not given back: {second}"
    );
}

/// Sends `piece` again and again for one second, or until the server closes.
fn drip(mut s: TcpStream, piece: &'static [u8]) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until && s.write_all(piece).is_ok() {
            std::thread::sleep(Duration::from_millis(20));
        }
    })
}

/// The slot must be free while the drip is still running.
fn assert_slot_back(addr: SocketAddr) {
    let host = format!("127.0.0.1:{}", addr.port());
    let within = Duration::from_millis(600);
    let reply = get_until(addr, &ok_get(&host), "HTTP/1.1 200", within);
    assert!(
        reply.starts_with("HTTP/1.1 200"),
        "slot still held: {reply}"
    );
}

#[test]
fn drip_after_reply_gives_the_slot_back_within_one_deadline() {
    let addr = start(FAST, body_ok);
    let mut a = connect(addr);
    a.write_all(&ok_get(&format!("127.0.0.1:{}", addr.port())))
        .expect("write");
    let mut first = [0u8; 12];
    a.read_exact(&mut first).expect("reply starts");
    let dripper = drip(a, b"x");
    assert_slot_back(addr);
    dripper.join().expect("dripper");
}

#[test]
fn drip_head_gives_the_slot_back_within_one_deadline() {
    let addr = start(FAST, body_ok);
    let mut a = connect(addr);
    a.write_all(b"GET /feed.json HTTP/1.1\r\n")
        .expect("head start");
    let dripper = drip(a, b"X: y\r\n");
    assert_slot_back(addr);
    dripper.join().expect("dripper");
}

#[test]
fn accept_error_waits_one_backoff() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let started = Instant::now();
    assert!(accept_once(&listener, Duration::from_millis(50)).is_none());
    assert!(
        started.elapsed() >= Duration::from_millis(50),
        "{:?}",
        started.elapsed()
    );
}

struct Closed;

impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn closed_stdout_is_an_error_not_a_panic() {
    let r = std::panic::catch_unwind(|| announce(&mut Closed, 8787));
    assert!(matches!(r, Ok(Err(_))), "announce must return the error");
}

#[test]
fn binds_the_loopback_address_only() {
    let listener = bind(0).expect("bind");
    let addr = listener.local_addr().expect("addr");
    assert!(addr.ip().is_loopback(), "bound {addr}");
    assert_ne!(addr.port(), 0);
}

/// A child process of this test. Dropping it stops that child and no other, also when an
/// assertion fails.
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

/// Exit code and stderr of a run that must end by itself.
fn finish(args: &[&str]) -> (Option<i32>, String) {
    let mut board = spawn(args);
    let until = Instant::now() + PATIENCE;
    let status = loop {
        if let Some(status) = board.0.try_wait().expect("try_wait") {
            break status;
        }
        assert!(Instant::now() < until, "{args:?} did not exit");
        std::thread::sleep(Duration::from_millis(10));
    };
    let mut err = String::new();
    let mut pipe = board.0.stderr.take().expect("stderr");
    pipe.read_to_string(&mut err).expect("read stderr");
    (status.code(), err)
}

#[test]
fn usage_errors_exit_2_and_say_so() {
    let cases: [(&[&str], &str); 4] = [
        (&["board"], "exactly one of"),
        (&["board", "--demo", "--port", "x"], "bad port"),
        (&["board", "--demo", "--port", "65536"], "bad port"),
        (&["board", "--demo", "extra"], "unknown arguments"),
    ];
    for (args, said) in cases {
        let (code, err) = finish(args);
        assert_eq!(code, Some(2), "{args:?}: {err}");
        assert!(err.contains(said), "{args:?}: {err}");
    }
}

#[test]
fn port_in_use_exits_1_with_a_message() {
    let holder = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = holder.local_addr().expect("addr").port().to_string();
    let (code, err) = finish(&["board", "--demo", "--port", &port]);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("cannot serve on"), "{err}");
}

#[test]
fn board_demo_serves_the_feed_on_the_url_it_prints() {
    let mut board = spawn(&["board", "--demo", "--port", "0"]);
    let out = board.0.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(out).read_line(&mut line);
        let _ = tx.send(line);
    });
    let line = rx.recv_timeout(PATIENCE).expect("URL line");
    let authority = line
        .trim_end()
        .strip_prefix("http://")
        .and_then(|u| u.strip_suffix("/feed.json"))
        .expect("URL shape");
    let addr: SocketAddr = authority.parse().expect("address");
    assert!(addr.ip().is_loopback(), "{line}");
    assert_ne!(addr.port(), 0, "{line}");
    let ok = get(addr, &ok_get(authority));
    assert!(ok.starts_with("HTTP/1.1 200 OK"), "{ok}");
    let (_, body) = ok.split_once("\r\n\r\n").expect("head ends");
    assert!(parse(body).is_ok(), "{body}");
    let foreign = get(addr, &ok_get("evil.example"));
    assert!(foreign.starts_with("HTTP/1.1 403"), "{foreign}");
}

#[test]
fn an_accept_that_fails_does_not_end_the_serving() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("non-blocking");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || serve_with(listener, FAST, now_ok, body_ok));
    // With nobody there yet, every accept fails.
    std::thread::sleep(FAST.backoff * 4);
    let ask = ok_get(&addr.to_string());
    let reply = get_until(addr, &ask, "HTTP/1.1 200", PATIENCE);
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
}
