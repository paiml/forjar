//! Loopback accept loop for the demo board. It admits connections and moves no request
//! bytes: everything about one admitted connection is `conn::handle`.

use crate::conn::{handle, response, TEXT};
use crate::feed::DEMO;
use crate::serve::demo_body;
use std::io::{self, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const REFUSE_WAIT: Duration = Duration::from_millis(100);

/// Limits of one connection and of the accept loop.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Time for the request head, and for the reply and its drain, each counted once.
    pub deadline: Duration,
    /// Connections served at once; more are refused with 503.
    pub max_conns: usize,
    /// Pause after an accept error.
    pub backoff: Duration,
}

/// The limits `run` serves with.
pub const LIMITS: Limits = Limits {
    deadline: Duration::from_secs(2),
    max_conns: 16,
    backoff: Duration::from_millis(50),
};

/// Binds the loopback address only; port 0 lets the system choose.
pub fn bind(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
}

/// Writes the feed URL line to `w`.
pub fn announce(w: &mut dyn Write, port: u16) -> io::Result<()> {
    announce_noted(w, port, "")
}

fn announce_noted(w: &mut dyn Write, port: u16, note: &str) -> io::Result<()> {
    writeln!(w, "http://127.0.0.1:{port}/feed.json{note}")
}

/// Binds, announces the URL with `note` after it, and serves until the process ends.
pub fn run(port: u16, note: &str) -> io::Result<()> {
    let listener = bind(port)?;
    announce_noted(&mut io::stdout(), listener.local_addr()?.port(), note)?;
    serve_with(listener, LIMITS, unix_now, |now| demo_body(DEMO, now));
    Ok(())
}

/// Accepts connections forever. Each one gets a thread while fewer than `max_conns` are open;
/// the rest are refused inline, with no thread.
pub fn serve_with(
    listener: TcpListener,
    limits: Limits,
    clock: fn() -> Option<u64>,
    body: fn(u64) -> Option<String>,
) {
    let active = Arc::new(AtomicUsize::new(0));
    loop {
        let Some(stream) = accept_once(&listener, limits.backoff) else {
            continue;
        };
        if active.load(Ordering::SeqCst) >= limits.max_conns {
            refuse(stream);
            continue;
        }
        active.fetch_add(1, Ordering::SeqCst);
        let slot = Slot(Arc::clone(&active));
        // A spawn error drops the closure, which drops the slot and the stream.
        let _ = thread::Builder::new().spawn(move || {
            let _slot = slot;
            handle(stream, limits.deadline, clock, body);
        });
    }
}

/// One accept. An error waits one `backoff` and gives no connection.
pub fn accept_once(listener: &TcpListener, backoff: Duration) -> Option<TcpStream> {
    match listener.accept() {
        Ok((stream, _)) => Some(stream),
        Err(_) => {
            thread::sleep(backoff);
            None
        }
    }
}

/// Answers a refused connection without waiting for the client: a short write, then close.
fn refuse(mut stream: TcpStream) {
    let _ = stream.set_write_timeout(Some(REFUSE_WAIT));
    let _ = stream.write_all(&response("503 Service Unavailable", TEXT, "busy\n"));
    let _ = stream.shutdown(Shutdown::Write);
}

/// One admitted connection; dropping it frees the place, also when the handler panics.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn unix_now() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}
