use super::*;
use crate::core::error::ErrorClass;
use std::net::Ipv4Addr;

const LO: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

fn mk_req(m: &str, p: &str, b: &str) -> HttpRequest {
    HttpRequest {
        method: m.into(),
        path: p.into(),
        body: b.into(),
        ..Default::default()
    }
}
fn raw_http(addr: SocketAddr, req: &str) -> String {
    let mut s = TcpStream::connect(addr).expect("connect");
    s.write_all(req.as_bytes()).expect("write");
    let mut out = String::new();
    s.read_to_string(&mut out).expect("read");
    out
}
fn post_cb(addr: SocketAddr, id: &str, kind: &str, body: &str) -> String {
    let n = body.len();
    let r = format!("POST /2018-06-01/runtime/invocation/{id}/{kind} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {n}\r\n\r\n{body}");
    raw_http(addr, &r)
}

#[test]
fn non_loopback_bind_refused() {
    let req = mk_req("GET", "/", "");
    for ip in [[0, 0, 0, 0], [192, 168, 1, 1]] {
        let addr = SocketAddr::from((ip, 8080));
        let err = RuntimeApiServer::bind(addr).err().expect("refuse");
        assert!(matches!(err, RuntimeError::NonLoopbackBind(i) if i == addr.ip()));
        assert_eq!(ForjarError::from(err).class(), ErrorClass::Validation);
        let ce = send_http_request(addr, &req, 100).expect_err("refuse");
        assert!(matches!(ce, RuntimeError::NonLoopbackBind(_)));
    }
}

#[test]
fn runtime_api_round_trip_and_error() {
    let srv = RuntimeApiServer::bind(LO).expect("bind");
    let addr = srv.addr();
    let get = "GET /2018-06-01/runtime/invocation/next HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
    let t = thread::spawn(move || {
        let next = raw_http(addr, get);
        assert!(next.contains("Lambda-Runtime-Aws-Request-Id: r1\r\n"));
        assert!(next.contains("Lambda-Runtime-Deadline-Ms: ") && next.ends_with("{\"hi\":1}"));
        assert!(post_cb(addr, "r1", "response", "{\"ok\":true}").starts_with("HTTP/1.1 202"));
        let _ = raw_http(addr, get);
        assert!(post_cb(addr, "r2", "error", "{\"err\":\"boom\"}").starts_with("HTTP/1.1 202"));
    });
    let ok = srv.serve_one("r1", "{\"hi\":1}", 2_000).expect("ok");
    assert_eq!(ok.request_id, "r1");
    assert_eq!(ok.body, "{\"ok\":true}");
    let err = srv.serve_one("r2", "{}", 2_000).expect_err("err");
    t.join().expect("join");
    let hit = matches!(err, RuntimeError::InvocationError(id, b) if id == "r2" && b == "{\"err\":\"boom\"}");
    assert!(hit);
}

#[test]
fn function_url_v2_envelope_golden() {
    let mut req = mk_req("POST", "/hook?a=1", "{}");
    req.headers.insert("x-test".into(), "1".into());
    let env = function_url_v2_envelope(&req);
    assert_eq!(env["version"], "2.0");
    assert_eq!(env["routeKey"], "$default");
    assert_eq!(env["rawPath"], "/hook");
    assert_eq!(env["rawQueryString"], "a=1");
    assert_eq!(env["headers"]["x-test"], "1");
    assert_eq!(env["requestContext"]["http"]["method"], "POST");
    assert_eq!(env["body"], "{}");
    assert_eq!(env["isBase64Encoded"], false);
}

#[test]
fn http_mode_round_trip_and_timeout_kills_child() {
    let listener = bind_loopback(LO).expect("bind");
    let addr = listener.local_addr().expect("addr");
    let srv = thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("accept");
        let (m, p, b) = read_http_req(&mut s, 2_000).expect("read");
        assert_eq!((m.as_str(), p.as_str()), ("POST", "/ping"));
        assert_eq!(b, "hi");
        write_resp(&mut s, "200 OK", "", "pong").expect("write");
    });
    let req = mk_req("POST", "/ping", "hi");
    let resp = send_http_request(addr, &req, 2_000).expect("http ok");
    srv.join().expect("join");
    assert_eq!((resp.status, resp.body.as_str()), (200, "pong"));
    let cfg = FunctionConfig {
        binary: PathBuf::from("/bin/sh"),
        args: vec!["-c".into(), "sleep 30".into()],
        env: BTreeMap::new(),
        timeout_ms: 120,
        bind_addr: LO,
    };
    let t0 = Instant::now();
    let e0 = invoke_aws(&cfg, "to", "{}").expect_err("aws timeout");
    assert!(matches!(e0, RuntimeError::Timeout(120)) && t0.elapsed() < Duration::from_secs(2));
    let t1 = Instant::now();
    let e1 = invoke_http(&cfg, &req).expect_err("http timeout");
    assert!(matches!(e1, RuntimeError::Timeout(120)) && t1.elapsed() < Duration::from_secs(2));
}
