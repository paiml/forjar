//! Socket tests for one connection. Port 0, short deadlines, no accept loop: each test
//! accepts one connection and calls `handle` on it in a thread.

use forjar_arbiter::conn::handle;
use forjar_arbiter::feed::DEMO;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_millis(300);

fn now_ok() -> Option<u64> {
    Some(1000)
}

fn body_ok(now: u64) -> Option<String> {
    forjar_arbiter::serve::demo_body(DEMO, now)
}

fn no_clock() -> Option<u64> {
    None
}

fn no_body(_: u64) -> Option<String> {
    None
}

/// Accepts one connection and serves it; the join handle returns how long `handle` took.
fn serve_one(
    clock: fn() -> Option<u64>,
    body: fn(u64) -> Option<String>,
) -> (SocketAddr, JoinHandle<Duration>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let worker = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let started = Instant::now();
        handle(stream, DEADLINE, clock, body);
        started.elapsed()
    });
    (addr, worker)
}

fn get(addr: SocketAddr, raw: &[u8]) -> String {
    let mut s = TcpStream::connect(addr).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let _ = s.write_all(raw);
    let _ = s.shutdown(Shutdown::Write);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    String::from_utf8_lossy(&out).into_owned()
}

fn split(reply: &str) -> (&str, &str) {
    reply.split_once("\r\n\r\n").expect("head ends")
}

fn assert_safe(reply: &str) {
    let (head, body) = split(reply);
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

fn request(path: &str, host: &str) -> Vec<u8> {
    format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes()
}

#[test]
fn every_reply_carries_the_safety_headers() {
    let cases: [(&str, &str); 4] = [
        ("/feed.json", "HTTP/1.1 200 OK"),
        ("/nope", "HTTP/1.1 404 Not Found"),
        ("/feed.json", "HTTP/1.1 403 Forbidden"),
        ("/feed.json", "HTTP/1.1 405 Method Not Allowed"),
    ];
    for (path, line) in cases {
        let (addr, worker) = serve_one(now_ok, body_ok);
        let host = format!("127.0.0.1:{}", addr.port());
        let raw = if line.contains("403") {
            request(path, "evil.example")
        } else if line.contains("405") {
            format!("POST {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes()
        } else {
            request(path, &host)
        };
        let reply = get(addr, &raw);
        assert!(reply.starts_with(line), "{reply}");
        assert_safe(&reply);
        worker.join().expect("handle");
    }
}

#[test]
fn oversized_head_is_refused_with_431() {
    let (addr, worker) = serve_one(now_ok, body_ok);
    let big = format!("GET / HTTP/1.1\r\nX-Pad: {}\r\n\r\n", "a".repeat(9 * 1024));
    let reply = get(addr, big.as_bytes());
    assert!(reply.starts_with("HTTP/1.1 431"), "{reply}");
    assert_safe(&reply);
    worker.join().expect("handle");
}

#[test]
fn clock_failure_answers_500_with_no_body() {
    let (addr, worker) = serve_one(no_clock, body_ok);
    let host = format!("127.0.0.1:{}", addr.port());
    let reply = get(addr, &request("/feed.json", &host));
    let (head, body) = split(&reply);
    assert!(head.starts_with("HTTP/1.1 500"), "{head}");
    assert!(body.is_empty(), "{body:?}");
    assert_safe(&reply);
    worker.join().expect("handle");
}

#[test]
fn body_failure_answers_500_with_no_body() {
    let (addr, worker) = serve_one(now_ok, no_body);
    let host = format!("127.0.0.1:{}", addr.port());
    let reply = get(addr, &request("/feed.json", &host));
    let (head, body) = split(&reply);
    assert!(head.starts_with("HTTP/1.1 500"), "{head}");
    assert!(body.is_empty(), "{body:?}");
    assert_safe(&reply);
    worker.join().expect("handle");
}

#[test]
fn drip_after_reply_returns_within_one_deadline() {
    let (addr, worker) = serve_one(now_ok, body_ok);
    let host = format!("127.0.0.1:{}", addr.port());
    let mut s = TcpStream::connect(addr).expect("connect");
    s.write_all(&request("/feed.json", &host)).expect("write");
    let mut sink = Vec::new();
    let mut buf = [0u8; 4096];
    let _ = s.read(&mut buf).map(|n| sink.extend_from_slice(&buf[..n]));
    for _ in 0..60 {
        if s.write_all(b"x").is_err() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let took = worker.join().expect("handle");
    assert!(took < DEADLINE * 3, "drain took {took:?}");
}

#[test]
fn drip_head_returns_within_one_deadline() {
    let (addr, worker) = serve_one(now_ok, body_ok);
    let mut s = TcpStream::connect(addr).expect("connect");
    for _ in 0..60 {
        if s.write_all(b"X-A: b\r\n").is_err() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let took = worker.join().expect("handle");
    assert!(took < DEADLINE * 3, "head read took {took:?}");
}

/// Sends `raw`, closes the write side and expects no reply at all.
fn assert_unanswered(raw: impl Fn(&str) -> String) {
    let (addr, worker) = serve_one(now_ok, body_ok);
    let reply = get(addr, raw(&format!("127.0.0.1:{}", addr.port())).as_bytes());
    assert!(reply.is_empty(), "{reply}");
    worker.join().expect("handle");
}

#[test]
fn head_cut_before_its_empty_line_is_not_answered() {
    assert_unanswered(|host| format!("GET /feed.json HTTP/1.1\r\nHost: {host}\r\n"));
}

#[test]
fn head_cut_inside_its_last_line_is_not_answered() {
    assert_unanswered(|host| format!("GET /feed.json HTTP/1.1\r\nHost: {host}"));
}

/// The reply to a well-formed request whose head, up to its empty line, is `len` bytes. With
/// `split`, the last byte of the empty line arrives in a second write after a short pause.
fn reply_to_head_of(len: usize, split: bool) -> String {
    let (addr, worker) = serve_one(now_ok, body_ok);
    let start = format!(
        "GET /feed.json HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Pad: ",
        addr.port()
    );
    let raw = format!("{start}{}\r\n\r\n", "a".repeat(len - start.len()));
    assert_eq!(raw.len(), len + 4);
    let cut = raw.len() - usize::from(split);
    let mut s = TcpStream::connect(addr).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    s.write_all(&raw.as_bytes()[..cut]).expect("first write");
    if split {
        thread::sleep(Duration::from_millis(100));
        let _ = s.write_all(&raw.as_bytes()[cut..]);
    }
    let _ = s.shutdown(Shutdown::Write);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    worker.join().expect("handle");
    String::from_utf8_lossy(&out).into_owned()
}

#[test]
fn head_at_the_size_limit_is_served() {
    let reply = reply_to_head_of(8 * 1024, false);
    assert!(reply.starts_with("HTTP/1.1 200 OK"), "{reply}");
}

#[test]
fn head_one_byte_over_the_size_limit_is_refused() {
    let reply = reply_to_head_of(8 * 1024 + 1, false);
    assert!(reply.starts_with("HTTP/1.1 431"), "{reply}");
}

#[test]
fn head_at_the_size_limit_split_in_its_empty_line_is_served() {
    let reply = reply_to_head_of(8 * 1024, true);
    assert!(reply.starts_with("HTTP/1.1 200 OK"), "{reply}");
}

#[test]
fn head_over_the_size_limit_split_in_its_empty_line_is_refused() {
    let reply = reply_to_head_of(8 * 1024 + 1, true);
    assert!(reply.starts_with("HTTP/1.1 431"), "{reply}");
}
