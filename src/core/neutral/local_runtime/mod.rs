//! FJ-SERVERLESS-001 W15: Local Lambda Runtime API emulator & HTTP mode (§5.1, §5.2).

use crate::core::error::ForjarError;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const NEXT_PATH: &str = "/2018-06-01/runtime/invocation/next";
type Result<T> = std::result::Result<T, RuntimeError>;

#[derive(Debug)]
pub enum RuntimeError {
    NonLoopbackBind(IpAddr),
    Timeout(u64),
    Io(io::Error),
    Spawn(String),
    InvocationError(String, String),
    Protocol(String),
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonLoopbackBind(ip) => write!(f, "non-loopback bind refused: {ip}"),
            Self::Timeout(ms) => write!(f, "timed out after {ms}ms"),
            Self::Io(e) => write!(f, "runtime I/O error: {e}"),
            Self::Spawn(m) => write!(f, "spawn failed: {m}"),
            Self::InvocationError(id, body) => write!(f, "{id} failed: {body}"),
            Self::Protocol(m) => write!(f, "protocol error: {m}"),
        }
    }
}

impl std::error::Error for RuntimeError {}
impl From<io::Error> for RuntimeError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<RuntimeError> for ForjarError {
    fn from(err: RuntimeError) -> Self {
        use RuntimeError::*;
        let m = err.to_string();
        match err {
            NonLoopbackBind(_) | Protocol(_) => ForjarError::validation(m),
            Timeout(_) | Io(_) => ForjarError::connection(m),
            Spawn(_) | InvocationError(..) => ForjarError::other(m),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FunctionConfig {
    pub binary: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub timeout_ms: u64,
    pub bind_addr: SocketAddr,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub path: String,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvocationResult {
    pub request_id: String,
    pub body: String,
}

/// Bind a TCP listener only on a loopback address (§5.2).
pub fn bind_loopback(addr: SocketAddr) -> Result<TcpListener> {
    if !addr.ip().is_loopback() {
        return Err(RuntimeError::NonLoopbackBind(addr.ip()));
    }
    Ok(TcpListener::bind(addr)?)
}
/// Build an AWS Lambda Function URL payload format 2.0 JSON envelope.
pub fn function_url_v2_envelope(req: &HttpRequest) -> Value {
    let (p, q) = req.path.split_once('?').unwrap_or((&req.path, ""));
    let http = json!({"method": req.method, "path": p, "protocol": "HTTP/1.1"});
    json!({"version": "2.0", "routeKey": "$default", "rawPath": p, "rawQueryString": q,
           "headers": req.headers, "requestContext": {"http": http},
           "body": req.body, "isBase64Encoded": false})
}
/// Loopback Lambda Runtime API v2018-06-01 emulator.
pub struct RuntimeApiServer {
    listener: TcpListener,
    addr: SocketAddr,
}
impl RuntimeApiServer {
    pub fn bind(addr: SocketAddr) -> Result<Self> {
        let listener = bind_loopback(addr)?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        Ok(Self { listener, addr })
    }
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
    pub fn serve_one(&self, id: &str, payload: &str, ms: u64) -> Result<InvocationResult> {
        let dl = Instant::now() + Duration::from_millis(ms);
        let dl_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(ms, |d| {
                u64::try_from(d.as_millis())
                    .unwrap_or(u64::MAX)
                    .saturating_add(ms)
            });
        let mut s = accept_until(&self.listener, dl, ms)?;
        let (m, p, _) = read_http_req(&mut s, ms)?;
        if m != "GET" || p != NEXT_PATH {
            let _ = write_resp(&mut s, "404 Not Found", "", "");
            return Err(RuntimeError::Protocol(format!("unexpected {m} {p}")));
        }
        let h = format!("Lambda-Runtime-Aws-Request-Id: {id}\r\nLambda-Runtime-Deadline-Ms: {dl_ms}\r\nContent-Type: application/json\r\n");
        write_resp(&mut s, "200 OK", &h, payload)?;
        drop(s);
        self.handle_outcome(id, dl, ms)
    }
    fn handle_outcome(&self, id: &str, dl: Instant, ms: u64) -> Result<InvocationResult> {
        let mut s = accept_until(&self.listener, dl, ms)?;
        let (m, p, body) = read_http_req(&mut s, ms)?;
        let base = format!("/2018-06-01/runtime/invocation/{id}");
        let request_id = id.into();
        if m == "POST" && p == format!("{base}/response") {
            write_resp(&mut s, "202 Accepted", "", "")?;
            return Ok(InvocationResult { request_id, body });
        }
        if m == "POST" && p == format!("{base}/error") {
            write_resp(&mut s, "202 Accepted", "", "")?;
            return Err(RuntimeError::InvocationError(request_id, body));
        }
        let _ = write_resp(&mut s, "404 Not Found", "", "");
        Err(RuntimeError::Protocol(format!("unexpected {m} {p}")))
    }
}

/// Spawn a function binary in AWS Lambda Runtime API mode and run one invocation.
pub fn invoke_aws(cfg: &FunctionConfig, id: &str, payload: &str) -> Result<InvocationResult> {
    let srv = RuntimeApiServer::bind(cfg.bind_addr)?;
    let _child = spawn_child(cfg, "AWS_LAMBDA_RUNTIME_API", &srv.addr().to_string())?;
    srv.serve_one(id, payload, cfg.timeout_ms)
}
/// Spawn a function binary in HTTP mode (`PORT=<port>`) and send one request.
pub fn invoke_http(cfg: &FunctionConfig, req: &HttpRequest) -> Result<HttpResponse> {
    let addr = bind_loopback(cfg.bind_addr)?.local_addr()?;
    let mut guard = spawn_child(cfg, "PORT", &addr.port().to_string())?;
    let dl = Instant::now() + Duration::from_millis(cfg.timeout_ms);
    loop {
        let rem = dl.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err(RuntimeError::Timeout(cfg.timeout_ms));
        }
        let rem_ms = u64::try_from(rem.as_millis().max(1)).unwrap_or(u64::MAX);
        match send_http_request(addr, req, rem_ms) {
            Err(RuntimeError::Io(e)) if e.kind() == ErrorKind::ConnectionRefused => {
                if guard.0.try_wait()?.is_some() {
                    return Err(RuntimeError::Spawn("child exited before listening".into()));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(RuntimeError::Timeout(_)) => return Err(RuntimeError::Timeout(cfg.timeout_ms)),
            other => return other,
        }
    }
}
/// Send one HTTP/1.1 request to an already-listening loopback server.
pub fn send_http_request(addr: SocketAddr, req: &HttpRequest, ms: u64) -> Result<HttpResponse> {
    if !addr.ip().is_loopback() {
        return Err(RuntimeError::NonLoopbackBind(addr.ip()));
    }
    let dur = Duration::from_millis(ms);
    let mut s = TcpStream::connect_timeout(&addr, dur).map_err(|e| map_io(e, ms))?;
    s.set_read_timeout(Some(dur))?;
    s.set_write_timeout(Some(dur))?;
    let mut h = String::new();
    for (k, v) in &req.headers {
        let _ = fmt::Write::write_fmt(&mut h, format_args!("{k}: {v}\r\n"));
    }
    let (m, p, b, n) = (&req.method, &req.path, &req.body, req.body.len());
    let req_s = format!("{m} {p} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {n}\r\n{h}\r\n{b}");
    s.write_all(req_s.as_bytes()).map_err(|e| map_io(e, ms))?;
    let mut resp = Vec::new();
    s.read_to_end(&mut resp).map_err(|e| map_io(e, ms))?;
    let txt = String::from_utf8_lossy(&resp);
    let Some((head, body)) = txt.split_once("\r\n\r\n") else {
        return Err(RuntimeError::Protocol("malformed response".into()));
    };
    let Some(status) = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()) else {
        return Err(RuntimeError::Protocol("bad status".into()));
    };
    let body = body.into();
    Ok(HttpResponse { status, body })
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = (self.0.kill(), self.0.wait());
    }
}
fn spawn_child(cfg: &FunctionConfig, k: &str, v: &str) -> Result<ChildGuard> {
    let mut c = Command::new(&cfg.binary);
    c.args(&cfg.args).envs(&cfg.env).env(k, v);
    c.stdin(Stdio::null());
    c.stdout(Stdio::null());
    c.stderr(Stdio::null());
    let child = c.spawn().map_err(|e| RuntimeError::Spawn(e.to_string()))?;
    Ok(ChildGuard(child))
}
fn accept_until(listener: &TcpListener, dl: Instant, ms: u64) -> Result<TcpStream> {
    loop {
        match listener.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false)?;
                let rem = dl.saturating_duration_since(Instant::now());
                let t = Some(rem.max(Duration::from_millis(1)));
                s.set_read_timeout(t)?;
                s.set_write_timeout(t)?;
                return Ok(s);
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if Instant::now() >= dl {
                    return Err(RuntimeError::Timeout(ms));
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(RuntimeError::Io(e)),
        }
    }
}
fn read_http_req(s: &mut TcpStream, ms: u64) -> Result<(String, String, String)> {
    let mut r = BufReader::new(s);
    let mut first = String::new();
    if r.read_line(&mut first).map_err(|e| map_io(e, ms))? == 0 {
        return Err(RuntimeError::Protocol("unexpected EOF".into()));
    }
    let mut it = first.split_whitespace();
    let (Some(m), Some(p)) = (it.next(), it.next()) else {
        return Err(RuntimeError::Protocol("bad request line".into()));
    };
    let clen = read_content_length(&mut r, ms)?;
    let mut body = vec![0u8; clen];
    r.read_exact(&mut body).map_err(|e| map_io(e, ms))?;
    let body = String::from_utf8_lossy(&body).into_owned();
    Ok((m.into(), p.into(), body))
}
fn read_content_length(r: &mut BufReader<&mut TcpStream>, ms: u64) -> Result<usize> {
    let (mut clen, mut line) = (0usize, String::new());
    while r.read_line(&mut line).map_err(|e| map_io(e, ms))? > 0 && line != "\r\n" && line != "\n" {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                clen = v.trim().parse().unwrap_or(0);
            }
        }
        line.clear();
    }
    Ok(clen)
}
fn write_resp(s: &mut TcpStream, status: &str, hdrs: &str, body: &str) -> Result<()> {
    let n = body.len();
    write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Length: {n}\r\nConnection: close\r\n{hdrs}\r\n{body}"
    )?;
    s.flush()?;
    Ok(())
}
fn map_io(e: io::Error, ms: u64) -> RuntimeError {
    match e.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => RuntimeError::Timeout(ms),
        _ => RuntimeError::Io(e),
    }
}

#[cfg(test)]
#[path = "tests_local_runtime.rs"]
mod tests;
