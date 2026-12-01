//! forjar#1474: a delivery the server refused must not be remembered as accepted.
//!
//! Before the fix the idempotency entry was admitted before the body was parsed
//! and before the event was sent, so a retry of a 400 or a 503 was answered
//! `200 duplicate_ignored` and the event was lost.

use super::tests_webhook_server::{
    config_for, free_port, request_bytes, send, sign, start, PORT_GUARD,
};
use super::webhook_server::run_webhook_server;
use super::webhook_sig::unix_now;
use crate::core::types::InfraEvent;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

fn signed_raw(body: &[u8]) -> Vec<u8> {
    let sig = sign("/webhook", body, unix_now());
    let (head, b) = request_bytes("/webhook", body, Some(&sig));
    [head, b].concat()
}

#[test]
fn rejected_delivery_is_not_reported_as_duplicate() {
    let srv = start(config_for(free_port()));
    let raw = signed_raw(b"not-json");

    let first = send(srv.port, &raw, None);
    let second = send(srv.port, &raw, None);

    assert!(first.starts_with("HTTP/1.1 400"), "first: {first}");
    assert!(first.contains("invalid_body"), "first: {first}");
    assert!(second.starts_with("HTTP/1.1 400"), "second: {second}");
    assert!(second.contains("invalid_body"), "second: {second}");
    assert!(srv.rx.recv_timeout(Duration::from_millis(300)).is_err());
}

#[test]
fn delivery_refused_by_closed_pipeline_is_not_reported_as_duplicate() {
    // Held for the whole test: the server must own its port while it runs.
    let _guard = PORT_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let port = free_port();
    let (tx, rx) = mpsc::channel::<InfraEvent>();
    drop(rx); // the event pipeline is gone: every send fails
    let shutdown = Arc::new(AtomicBool::new(false));
    let s2 = Arc::clone(&shutdown);
    let cfg = config_for(port);
    std::thread::spawn(move || {
        let _ = run_webhook_server(&cfg, tx, s2);
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && TcpStream::connect(("127.0.0.1", port)).is_err() {
        std::thread::sleep(Duration::from_millis(10));
    }

    let raw = signed_raw(br#"{"action":"once"}"#);
    let first = send(port, &raw, None);
    let second = send(port, &raw, None);
    shutdown.store(true, Ordering::Relaxed);

    assert!(first.starts_with("HTTP/1.1 503"), "first: {first}");
    assert!(first.contains("event_pipeline_closed"), "first: {first}");
    assert!(second.starts_with("HTTP/1.1 503"), "second: {second}");
    assert!(second.contains("event_pipeline_closed"), "second: {second}");
}
