//! One connection, from its request head to the drain after its reply. Routing, the head
//! parser and the body come from `serve`; nothing here decides what is served.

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
const TEXT: &str = "Content-Type: text/plain; charset=utf-8\r\n";
const ALLOW: &str = "Allow: GET\r\nContent-Type: text/plain; charset=utf-8\r\n";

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
    mut stream: TcpStream,
    deadline: Duration,
    clock: fn() -> Option<u64>,
    body: fn(u64) -> Option<String>,
) {
    // A stream from a non-blocking listener can be non-blocking itself.
    if stream.set_nonblocking(false).is_err() {
        return;
    }
    let head = match read_head(&mut stream, after(deadline)) {
        Head::Ready(h) => h,
        Head::TooLarge(head_only) => {
            let line = "431 Request Header Fields Too Large";
            return answer(stream, deadline, head_only, line, TEXT, "head too large\n");
        }
        Head::Gone => return,
    };
    let (method, path, host) = parse_head(&head);
    let port = stream.local_addr().map_or(0, |a| a.port());
    let (line, extra, text): (_, _, Cow<str>) = match route(method, path, host, port) {
        Status::Ok => match clock().and_then(body) {
            Some(b) => ("200 OK", JSON, b.into()),
            None => ("500 Internal Server Error", TEXT, "".into()),
        },
        Status::Forbidden => ("403 Forbidden", TEXT, "forbidden\n".into()),
        Status::MethodNotAllowed => (
            "405 Method Not Allowed",
            ALLOW,
            "method not allowed\n".into(),
        ),
        Status::NotFound => ("404 Not Found", TEXT, "not found\n".into()),
    };
    let head_only = head.starts_with("HEAD ");
    answer(stream, deadline, head_only, line, extra, &text);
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

/// Writes one reply, without its body if `head_only`, and drains the client. The write and
/// the drain share one deadline.
fn answer(
    mut stream: TcpStream,
    wait: Duration,
    head_only: bool,
    line: &str,
    extra: &str,
    body: &str,
) {
    let deadline = after(wait);
    let mut bytes = response(line, extra, body);
    if head_only {
        bytes.truncate(bytes.len() - body.len());
    }
    if send(&mut stream, deadline, &bytes) {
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
mod tests {
    use super::retry;
    use std::io::{Error, ErrorKind};
    use std::thread;
    use std::time::{Duration, Instant};

    fn interrupted() -> Error {
        Error::from(ErrorKind::Interrupted)
    }

    #[test]
    fn an_interrupted_call_is_made_again() {
        let mut calls = 0;
        let got = retry(Instant::now() + Duration::from_secs(5), |_| {
            calls += 1;
            if calls < 3 {
                Err(interrupted())
            } else {
                Ok(7)
            }
        });
        assert_eq!((got, calls), (Some(7), 3));
    }

    #[test]
    fn interrupts_never_extend_the_deadline() {
        let wait = Duration::from_millis(100);
        let mut lefts = Vec::new();
        let got: Option<usize> = retry(Instant::now() + wait, |left| {
            lefts.push(left);
            thread::sleep(Duration::from_millis(10));
            Err(interrupted())
        });
        assert_eq!(got, None);
        assert!(lefts.len() > 1, "{lefts:?}");
        assert!(lefts[0] <= wait, "{lefts:?}");
        assert!(lefts.windows(2).all(|w| w[1] < w[0]), "{lefts:?}");
    }

    #[test]
    fn any_other_error_ends_the_call() {
        let mut calls = 0;
        let got: Option<usize> = retry(Instant::now() + Duration::from_secs(5), |_| {
            calls += 1;
            Err(Error::from(ErrorKind::ConnectionReset))
        });
        assert_eq!((got, calls), (None, 1));
    }
}
