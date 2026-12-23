//! One connection, from its request head to the drain after its reply. Routing, the head
//! parser and the body come from `serve`; nothing here decides what is served.

use crate::assets::{Assets, HTML, HTML_HEADERS};
use crate::serve::{parse_head, route, Status};
use std::borrow::Cow;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};

const MAX_HEAD: usize = 8 * 1024;
const DRAIN_MAX: usize = 1 << 20;
/// A longer `deadline` is cut to this, so that no value can overflow the clock.
const MAX_WAIT: Duration = Duration::from_secs(3600);
const JSON: &str = "Content-Type: application/json\r\n";
pub(crate) const TEXT: &str = "Content-Type: text/plain; charset=utf-8\r\n";
const ALLOW: &str = "Allow: GET\r\nContent-Type: text/plain; charset=utf-8\r\n";
const SCRIPT: &str = "Content-Type: text/javascript; charset=utf-8\r\n";
const WASM: &str = "Content-Type: application/wasm\r\n";

enum Head {
    Ready(String),
    /// Too large; true for a HEAD request.
    TooLarge(bool),
    Gone,
}

/// Serves one connection: reads the head, routes it, writes one reply and drains the client.
/// The head has one `deadline`; the reply and its drain share a second one. A clock or body
/// failure answers 500 with no body, and no reply to a HEAD request has a body.
pub fn handle(
    stream: TcpStream,
    deadline: Duration,
    clock: fn() -> Option<u64>,
    body: impl Fn(u64) -> Option<String>,
) {
    handle_with(stream, deadline, clock, body, None);
}

/// `handle` with the page's files; without them the page's three paths are not found.
pub fn handle_with(
    mut stream: TcpStream,
    deadline: Duration,
    clock: fn() -> Option<u64>,
    body: impl Fn(u64) -> Option<String>,
    assets: Option<&Assets>,
) {
    // A stream from a non-blocking listener can be non-blocking itself.
    if stream.set_nonblocking(false).is_err() {
        return;
    }
    let head = match read_head(&mut stream, after(deadline)) {
        Head::Ready(h) => h,
        Head::TooLarge(head_only) => {
            let line = "431 Request Header Fields Too Large";
            return answer(stream, deadline, head_only, line, TEXT, b"head too large\n");
        }
        Head::Gone => return,
    };
    let (method, path, host) = parse_head(&head);
    let port = stream.local_addr().map_or(0, |a| a.port());
    let status = route(method, path, host, port);
    let (line, extra, out) = reply(status, clock, &body, assets);
    let head_only = head.starts_with("HEAD ");
    answer(stream, deadline, head_only, line, extra, &out);
}

/// Status line, own headers and body for what `route` answered.
fn reply<'a>(
    status: Status,
    clock: fn() -> Option<u64>,
    body: &dyn Fn(u64) -> Option<String>,
    assets: Option<&'a Assets>,
) -> (&'static str, &'static str, Cow<'a, [u8]>) {
    let plain = |line, extra, text: &'static str| (line, extra, Cow::Borrowed(text.as_bytes()));
    let file = |extra, bytes| ("200 OK", extra, Cow::Borrowed(bytes));
    match (status, assets) {
        (Status::Ok, _) => match clock().and_then(body) {
            Some(b) => ("200 OK", JSON, b.into_bytes().into()),
            None => plain("500 Internal Server Error", TEXT, ""),
        },
        (Status::Page, Some(_)) => file(HTML_HEADERS, HTML.as_bytes()),
        (Status::Script, Some(a)) => file(SCRIPT, &a.script),
        (Status::Wasm, Some(a)) => file(WASM, &a.wasm),
        (Status::Forbidden, _) => plain("403 Forbidden", TEXT, "forbidden\n"),
        (Status::MethodNotAllowed, _) => {
            plain("405 Method Not Allowed", ALLOW, "method not allowed\n")
        }
        _ => plain("404 Not Found", TEXT, "not found\n"),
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
        // The empty line may have begun in the 3 bytes before the new data.
        let from = buf.len().saturating_sub(3);
        buf.extend_from_slice(&chunk[..n]);
        if let Some(at) = buf[from..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = from + at;
            return if end > MAX_HEAD {
                Head::TooLarge(buf.starts_with(b"HEAD "))
            } else {
                Head::Ready(String::from_utf8_lossy(&buf[..end]).into_owned())
            };
        }
        // A head at the limit may still hold 3 of the 4 bytes of its terminator here.
        if buf.len() > MAX_HEAD + 3 {
            return Head::TooLarge(buf.starts_with(b"HEAD "));
        }
    }
}

/// The bytes of one reply, with the headers every reply carries.
pub(crate) fn response(line: &str, extra: &str, body: &str) -> Vec<u8> {
    let mut bytes = header(line, extra, body.len()).into_bytes();
    bytes.extend_from_slice(body.as_bytes());
    bytes
}

/// The head of a reply whose body is `length` bytes.
fn header(line: &str, extra: &str, length: usize) -> String {
    format!(
        "HTTP/1.1 {line}\r\n{extra}Content-Length: {length}\r\nConnection: close\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n"
    )
}

/// Writes one reply, without its body if `head_only`, and drains the client. The write and
/// the drain share one deadline.
fn answer(
    mut stream: TcpStream,
    wait: Duration,
    head_only: bool,
    line: &str,
    extra: &str,
    body: &[u8],
) {
    let deadline = after(wait);
    let head = header(line, extra, body.len());
    let rest: &[u8] = if head_only { &[] } else { body };
    if send(&mut stream, deadline, head.as_bytes()) && send(&mut stream, deadline, rest) {
        let _ = stream.shutdown(Shutdown::Write);
        drain(&mut stream, deadline);
    }
}

/// Writes all of `bytes` before `deadline`. False when the client stops taking them.
fn send(stream: &mut TcpStream, deadline: Instant, bytes: &[u8]) -> bool {
    let mut rest = bytes;
    while !rest.is_empty() {
        let wrote = retry(deadline, |left| {
            stream.set_write_timeout(Some(left))?;
            stream.write(rest)
        });
        match wrote {
            Some(n) if n > 0 => rest = &rest[n..],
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
    let read = retry(deadline, |left| {
        stream.set_read_timeout(Some(left))?;
        stream.read(chunk)
    });
    read.filter(|&n| n > 0)
}

/// Runs `call` with the time left before `deadline`, again while a signal interrupts it.
/// `None` once the deadline has passed or on any other error.
fn retry<T>(deadline: Instant, mut call: impl FnMut(Duration) -> io::Result<T>) -> Option<T> {
    loop {
        match call(remaining(deadline)?) {
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            done => return done.ok(),
        }
    }
}

/// The instant `wait` from now, with `wait` cut to `MAX_WAIT`.
fn after(wait: Duration) -> Instant {
    Instant::now() + wait.min(MAX_WAIT)
}

/// Time left before `deadline`, or `None` once it has passed.
fn remaining(deadline: Instant) -> Option<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
}

#[cfg(test)]
mod tests;
