//! One connection, from its request head to the drain after its reply. Routing, the head
//! parser and the body come from `serve`; nothing here decides what is served.

use crate::serve::{parse_head, route, Status};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};

const MAX_HEAD: usize = 8 * 1024;
const DRAIN_MAX: usize = 1 << 20;
const JSON: &str = "Content-Type: application/json\r\n";
const TEXT: &str = "Content-Type: text/plain; charset=utf-8\r\n";
const ALLOW: &str = "Allow: GET\r\nContent-Type: text/plain; charset=utf-8\r\n";

enum Head {
    Ready(String),
    TooLarge,
    Gone,
}

/// Serves one connection: reads the head, routes it, writes one reply and drains the client.
/// The head has one `deadline`; the reply and its drain share a second one. A clock or body
/// failure answers 500 with no body.
pub fn handle(
    mut stream: TcpStream,
    deadline: Duration,
    clock: fn() -> Option<u64>,
    body: fn(u64) -> Option<String>,
) {
    let head = match read_head(&mut stream, Instant::now() + deadline) {
        Head::Ready(h) => h,
        Head::TooLarge => {
            return answer(
                stream,
                deadline,
                "431 Request Header Fields Too Large",
                TEXT,
                "head too large\n",
            )
        }
        Head::Gone => return,
    };
    let (method, path, host) = parse_head(&head);
    let port = stream.local_addr().map_or(0, |a| a.port());
    match route(method, path, host, port) {
        Status::Ok => match clock().and_then(body) {
            Some(b) => answer(stream, deadline, "200 OK", JSON, &b),
            None => answer(stream, deadline, "500 Internal Server Error", TEXT, ""),
        },
        Status::Forbidden => answer(stream, deadline, "403 Forbidden", TEXT, "forbidden\n"),
        Status::MethodNotAllowed => answer(
            stream,
            deadline,
            "405 Method Not Allowed",
            ALLOW,
            "method not allowed\n",
        ),
        Status::NotFound => answer(stream, deadline, "404 Not Found", TEXT, "not found\n"),
    }
}

/// Reads until the blank line ends the head, within one deadline and under `MAX_HEAD`.
fn read_head(stream: &mut TcpStream, deadline: Instant) -> Head {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let Some(n) = read_some(stream, deadline, &mut chunk) else {
            return Head::Gone;
        };
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            return if end > MAX_HEAD {
                Head::TooLarge
            } else {
                Head::Ready(String::from_utf8_lossy(&buf[..end]).into_owned())
            };
        }
        // A head at the limit may still hold 3 of the 4 bytes of its terminator here.
        if buf.len() > MAX_HEAD + 3 {
            return Head::TooLarge;
        }
    }
}

/// The bytes of one reply, with the headers every reply carries.
fn response(line: &str, extra: &str, body: &str) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 {line}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        body.len()
    );
    let mut bytes = head.into_bytes();
    bytes.extend_from_slice(body.as_bytes());
    bytes
}

/// Writes one reply and drains the client. The write and the drain share one deadline.
fn answer(mut stream: TcpStream, wait: Duration, line: &str, extra: &str, body: &str) {
    let deadline = Instant::now() + wait;
    if send(&mut stream, deadline, &response(line, extra, body)) {
        let _ = stream.shutdown(Shutdown::Write);
        drain(&mut stream, deadline);
    }
}

/// Writes all of `bytes` before `deadline`. False when the client stops taking them.
fn send(stream: &mut TcpStream, deadline: Instant, bytes: &[u8]) -> bool {
    let mut rest = bytes;
    while !rest.is_empty() {
        let Some(left) = remaining(deadline) else {
            return false;
        };
        if stream.set_write_timeout(Some(left)).is_err() {
            return false;
        }
        match stream.write(rest) {
            Ok(n) if n > 0 => rest = &rest[n..],
            _ => return false,
        }
    }
    true
}

/// Reads what the client still sends, up to `DRAIN_MAX` and `deadline`.
fn drain(stream: &mut TcpStream, deadline: Instant) {
    let mut sink = [0u8; 1024];
    let mut total = 0usize;
    while total < DRAIN_MAX {
        let Some(n) = read_some(stream, deadline, &mut sink) else {
            break;
        };
        total += n;
    }
}

/// One read under what is left of `deadline`. `Some(n)` only when bytes arrived.
fn read_some(stream: &mut TcpStream, deadline: Instant, chunk: &mut [u8]) -> Option<usize> {
    stream.set_read_timeout(Some(remaining(deadline)?)).ok()?;
    stream.read(chunk).ok().filter(|&n| n > 0)
}

/// Time left before `deadline`, or `None` once it has passed.
fn remaining(deadline: Instant) -> Option<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
}
