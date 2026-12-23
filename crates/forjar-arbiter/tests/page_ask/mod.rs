//! One request to a served page, for the test files that ask for one.

use forjar_arbiter::assets::Assets;
use forjar_arbiter::conn::handle_with;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

pub const SCRIPT: &[u8] = b"export default function init() {}\n";
/// Holds bytes that are not UTF-8, so a reply that passes through text shows.
pub const WASM: &[u8] = &[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0xff, 0xfe];

pub fn now_ok() -> Option<u64> {
    Some(1000)
}

pub fn body_ok(_: u64) -> Option<String> {
    Some("{}".to_string())
}

/// One request on one connection, served with or without the page's files.
pub fn ask(with_files: bool, method: &str, path: &str) -> (String, Vec<u8>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let worker = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let files = Assets {
            script: SCRIPT.to_vec(),
            wasm: WASM.to_vec(),
        };
        let files = with_files.then_some(&files);
        handle_with(stream, Duration::from_secs(2), now_ok, body_ok, files);
    });
    let reply = fetch(addr, method, path);
    worker.join().expect("handle");
    reply
}

/// The reply's head as text and its body as bytes.
pub fn fetch(addr: SocketAddr, method: &str, path: &str) -> (String, Vec<u8>) {
    let mut s = TcpStream::connect(addr).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let raw = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\n\r\n");
    s.write_all(raw.as_bytes()).expect("write");
    let _ = s.shutdown(Shutdown::Write);
    let mut out = Vec::new();
    s.read_to_end(&mut out).expect("read");
    let at = out
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("head ends");
    let head = String::from_utf8(out[..at].to_vec()).expect("head is text");
    (head, out[at + 4..].to_vec())
}
