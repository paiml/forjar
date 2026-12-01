//! Replay de-duplication against extra and re-cased `v1=` elements.

use super::*;

/// Extra `v1=` elements must not change the delivery id: a captured request
/// re-sent with a decoy `v1` ahead of the real digest is a duplicate.
#[test]
fn extra_v1_does_not_replay_a_delivery() {
    let srv = start(config_for(free_port()));
    let body = br#"{"action":"once"}"#;
    let t = unix_now();
    let sig = sign("/webhook", body, t);
    let real = sig.split("v1=").nth(1).unwrap().to_string();
    let (head, b) = request_bytes("/webhook", body, Some(&sig));
    let first = send(srv.port, &[head, b].concat(), None);
    assert!(first.starts_with("HTTP/1.1 200"), "first: {first}");

    let decoy = format!("t={t},v1={},v1={real}", "0".repeat(64));
    let (head, b) = request_bytes("/webhook", body, Some(&decoy));
    let second = send(srv.port, &[head, b].concat(), None);
    assert!(second.contains("duplicate_ignored"), "second: {second}");
    assert!(srv.rx.recv_timeout(Duration::from_secs(2)).is_ok());
    assert!(srv.rx.recv_timeout(Duration::from_millis(300)).is_err());
}

/// Upper-casing the real digest is the same delivery, not a new one.
#[test]
fn uppercased_v1_does_not_replay_a_delivery() {
    let srv = start(config_for(free_port()));
    let body = br#"{"action":"once"}"#;
    let t = unix_now();
    let sig = sign("/webhook", body, t);
    let real = sig.split("v1=").nth(1).unwrap().to_string();
    let (head, b) = request_bytes("/webhook", body, Some(&sig));
    let first = send(srv.port, &[head, b].concat(), None);
    assert!(first.starts_with("HTTP/1.1 200"), "first: {first}");

    let upper = format!("t={t},v1={}", real.to_uppercase());
    let (head, b) = request_bytes("/webhook", body, Some(&upper));
    let second = send(srv.port, &[head, b].concat(), None);
    assert!(second.contains("duplicate_ignored"), "second: {second}");
    assert!(srv.rx.recv_timeout(Duration::from_secs(2)).is_ok());
    assert!(srv.rx.recv_timeout(Duration::from_millis(300)).is_err());
}
