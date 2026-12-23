//! Loopback accept loop for the demo board. It admits connections and moves no request
//! bytes: everything about one admitted connection is `conn::handle`.

use crate::arbiter;
use crate::assets::Assets;
use crate::conn::{handle_with, response, TEXT};
use crate::feed::DEMO;
use crate::github::{Repo, Watch};
use crate::serve::demo_body;
use std::io::{self, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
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
    writeln!(w, "http://127.0.0.1:{port}/feed.json")
}

/// Binds, announces the feed URL and, with page files, the page URL, then serves until the
/// process ends. The feed is read from the state folder `state`, or is the demo without one.
/// With a state folder, the merges of `repo` are asked of GitHub.
pub fn run(
    port: u16,
    assets: Option<Assets>,
    state: Option<PathBuf>,
    repo: Option<Repo>,
) -> io::Result<()> {
    let listener = bind(port)?;
    let port = listener.local_addr()?.port();
    announce(&mut io::stdout(), port)?;
    if assets.is_some() {
        writeln!(io::stdout(), "http://127.0.0.1:{port}/")?;
    }
    let watch = repo.map(|repo| Watch::start(repo, unix_now));
    let body = move |now| match &state {
        Some(dir) => {
            let more = watch.as_ref().map(|w| w.facts(now)).unwrap_or_default();
            arbiter::body_with(dir, now, more)
        }
        None => demo_body(DEMO, now),
    };
    serve_assets(listener, LIMITS, unix_now, body, assets.map(Arc::new));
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
    serve_assets(listener, limits, clock, body, None);
}

/// `serve_with`, with the page's files.
pub fn serve_assets(
    listener: TcpListener,
    limits: Limits,
    clock: fn() -> Option<u64>,
    body: impl Fn(u64) -> Option<String> + Clone + Send + 'static,
    assets: Option<Arc<Assets>>,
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
        let (assets, body) = (assets.clone(), body.clone());
        // A spawn error drops the closure, which drops the slot and the stream.
        let _ = thread::Builder::new().spawn(move || {
            let _slot = slot;
            handle_with(stream, limits.deadline, clock, body, assets.as_deref());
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

/// One admitted connection; dropping it frees the place. A panic of the handler frees it too,
/// in builds that unwind.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(crate) fn unix_now() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}
