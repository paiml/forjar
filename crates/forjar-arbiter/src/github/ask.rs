//! The one child process: a program run under `timeout`. At the deadline TERM goes to the
//! whole group of `timeout`, so a program that obeys TERM ends with its children. For one that
//! ignores TERM only the answer is bounded (GNU `timeout` then ends its children too).

use std::io::{ErrorKind, Read};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// The largest answer that is read.
pub const MAX_ANSWER: u64 = 1 << 20;

/// What `program` printed, run under `timeout` with a deadline of `secs`; `None` unless it
/// ended with exit 0 or 1 and at most [`MAX_ANSWER`] bytes of UTF-8. Returns within `secs` + 5,
/// whoever still holds its output. Its stderr is dropped.
pub fn ask(program: &Path, args: &[String], secs: u64) -> Option<String> {
    // A socket, not a pipe: its reads can be given a time limit.
    let (ours, theirs) = UnixStream::pair().ok()?;
    let mut child = Command::new("timeout")
        .args(["-k", "2", &secs.to_string()])
        .arg(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(OwnedFd::from(theirs)))
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let last = Instant::now() + Duration::from_secs(secs + 5);
    // Our end is closed here, so that a program still writing is not held by it.
    let text = read_all(ours, last);
    let good = ended(&mut child, last);
    String::from_utf8(text?).ok().filter(|_| good)
}

/// All of `from` up to its end; `None` at `last`, over [`MAX_ANSWER`], or on an error.
fn read_all(mut from: UnixStream, last: Instant) -> Option<Vec<u8>> {
    let (mut text, mut part) = (Vec::new(), [0; 8192]);
    while text.len() as u64 <= MAX_ANSWER {
        let left = last.checked_duration_since(Instant::now())?;
        // A zero time is refused, and ends the reading too.
        from.set_read_timeout(Some(left)).ok()?;
        match from.read(&mut part) {
            Ok(0) => return Some(text),
            Ok(n) => text.extend_from_slice(&part[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    None
}

/// Waits for exit 0 or 1. At `last`, past the program's own deadline, `timeout` is killed.
fn ended(child: &mut Child, last: Instant) -> bool {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return matches!(status.code(), Some(0 | 1)),
            Ok(None) if Instant::now() < last => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}
