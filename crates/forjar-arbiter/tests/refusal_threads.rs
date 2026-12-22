//! A refused connection must not cost a thread. Linux only, and alone in its own test binary
//! so no other test's threads are counted.

#![cfg(target_os = "linux")]

use forjar_arbiter::feed::DEMO;
use forjar_arbiter::server::{serve_with, Limits};
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const REFUSALS: usize = 2000;

fn threads() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").expect("proc status");
    status
        .lines()
        .find_map(|l| l.strip_prefix("Threads:"))
        .and_then(|n| n.trim().parse().ok())
        .expect("Threads line")
}

fn now_ok() -> Option<u64> {
    Some(1000)
}

fn body_ok(now: u64) -> Option<String> {
    forjar_arbiter::serve::demo_body(DEMO, now)
}

fn refused(addr: std::net::SocketAddr) -> bool {
    let mut s = TcpStream::connect(addr).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let mut reply = String::new();
    let _ = s.read_to_string(&mut reply);
    reply.starts_with("HTTP/1.1 503")
}

/// A thread made per refusal may live only microseconds, so the count is sampled without
/// pause over many refusals. With no thread made, the peak cannot rise at all.
#[test]
fn refusals_do_not_each_cost_a_thread() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let limits = Limits {
        deadline: Duration::from_secs(60),
        max_conns: 1,
        backoff: Duration::from_millis(50),
    };
    std::thread::spawn(move || serve_with(listener, limits, now_ok, body_ok));
    let held = TcpStream::connect(addr).expect("hold the one slot");
    assert!(refused(addr), "the board is not full");

    let done = Arc::new(AtomicBool::new(false));
    let peak = Arc::new(AtomicUsize::new(0));
    let sampler = {
        let (done, peak) = (Arc::clone(&done), Arc::clone(&peak));
        std::thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                peak.fetch_max(threads(), Ordering::SeqCst);
            }
        })
    };
    let before = threads();
    let count = (0..REFUSALS).filter(|_| refused(addr)).count();
    done.store(true, Ordering::SeqCst);
    sampler.join().expect("sampler");
    assert_eq!(count, REFUSALS);
    let peak = peak.load(Ordering::SeqCst);
    assert!(
        peak <= before,
        "threads rose from {before} to {peak} during {REFUSALS} refusals"
    );
    drop(held);
}
