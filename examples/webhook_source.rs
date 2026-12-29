//! Example: Webhook event source and server (FJ-3104, FJ-3105)
//!
//! Demonstrates webhook request validation, HMAC signature
//! verification, conversion to InfraEvent, and the webhook_server
//! module for starting/stopping a live listener.
//!
//! ```bash
//! cargo run --example webhook_source
//! ```

use forjar::core::webhook_server;
use forjar::core::webhook_source::{
    parse_json_payload, request_to_event, validate_request, WebhookConfig, WebhookRequest,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

fn demo_default_config(config: &WebhookConfig) {
    println!("1. Default Config:");
    println!("   Port: {}", config.port);
    println!("   Max body: {} bytes", config.max_body_bytes);
    println!("   Allowed paths: {:?}", config.allowed_paths);
    println!(
        "   Secret: {}",
        if config.secret.is_some() {
            "set"
        } else {
            "none"
        }
    );
}

fn demo_request_validation(config: &WebhookConfig) -> WebhookRequest {
    println!("\n2. Request Validation:");
    let good_req = WebhookRequest {
        method: "POST".into(),
        path: "/webhook".into(),
        headers: HashMap::new(),
        body: r#"{"action":"deploy","env":"production"}"#.as_bytes().to_vec(),
        source_ip: Some("10.0.0.1".into()),
    };
    println!(
        "   POST /webhook (valid body)  → {:?}",
        validate_request(config, &good_req)
    );

    let get_req = WebhookRequest {
        method: "GET".into(),
        path: "/webhook".into(),
        headers: HashMap::new(),
        body: Vec::new(),
        source_ip: None,
    };
    println!(
        "   GET  /webhook               → {:?}",
        validate_request(config, &get_req)
    );

    let bad_path = WebhookRequest {
        method: "POST".into(),
        path: "/admin/hack".into(),
        headers: HashMap::new(),
        body: "{}".as_bytes().to_vec(),
        source_ip: None,
    };
    println!(
        "   POST /admin/hack            → {:?}",
        validate_request(config, &bad_path)
    );
    good_req
}

fn demo_hmac_verification() {
    println!("\n3. HMAC Signature Verification:");
    let secret = "my-webhook-secret";
    let body = r#"{"event":"deploy"}"#;
    let t_now = forjar::core::webhook_sig::unix_now();
    let signed =
        forjar::core::webhook_sig::canonical_payload(t_now, "POST", "/webhook", body.as_bytes());
    let sig = format!(
        "t={t_now},v1={}",
        forjar::core::webhook_sig::compute_hmac_hex(secret.as_bytes(), &signed)
    );
    println!("   Secret: {secret}");
    println!("   Signature: {}...", &sig[..16]);

    let signed_config = WebhookConfig {
        secret: Some(secret.into()),
        ..WebhookConfig::default()
    };
    let mut signed_req = WebhookRequest {
        method: "POST".into(),
        path: "/webhook".into(),
        headers: HashMap::new(),
        body: body.as_bytes().to_vec(),
        source_ip: None,
    };
    signed_req.headers.insert("x-forjar-signature".into(), sig);
    println!(
        "   Valid signature   → {:?}",
        validate_request(&signed_config, &signed_req)
    );
    signed_req
        .headers
        .insert("x-forjar-signature".into(), "bad".into());
    println!(
        "   Invalid signature → {:?}",
        validate_request(&signed_config, &signed_req)
    );
}

fn demo_payload_and_event(good_req: &WebhookRequest) {
    println!("\n4. JSON Payload Parsing:");
    let payloads = [
        r#"{"action":"restart","service":"nginx"}"#,
        r#"{"count":42,"tags":["web","prod"]}"#,
    ];
    for body in &payloads {
        match parse_json_payload(body.as_bytes()) {
            Ok(kv) => {
                let pairs: Vec<_> = kv.iter().map(|(k, v)| format!("{k}={v}")).collect();
                println!("   {} → {}", body, pairs.join(", "));
            }
            Err(e) => println!("   {} → ERROR: {e}", body),
        }
    }

    println!("\n5. Request → InfraEvent:");
    let event = request_to_event(good_req, None, None).unwrap();
    println!("   Type: {:?}", event.event_type);
    println!("   Payload:");
    for (k, v) in &event.payload {
        println!("     {k}: {v}");
    }

    println!("\n6. Response Formatting:");
    let resp = String::from_utf8(forjar::core::webhook_http::response(200, "accepted")).unwrap();
    println!("   200: {}", resp.lines().next().unwrap());
    let resp =
        String::from_utf8(forjar::core::webhook_http::response(401, "unauthorized")).unwrap();
    println!("   401: {}", resp.lines().next().unwrap());
}

fn send_test_webhook(port: u16) {
    use std::io::Write;
    let payload = r#"{"action":"deploy","env":"staging"}"#;
    let raw = format!(
        "POST /webhook HTTP/1.1\r\nHost: localhost\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{}",
        payload.len(),
        payload
    );
    if let Ok(mut stream) = std::net::TcpStream::connect(format!("127.0.0.1:{port}")) {
        let _ = stream.write_all(raw.as_bytes());
    }
}

fn demo_webhook_server() {
    println!("\n7. Webhook Server (start/receive/stop):");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let cfg = WebhookConfig {
        port,
        ..WebhookConfig::default()
    };
    let (tx, rx) = mpsc::channel();
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_clone = Arc::clone(&shutdown);

    let handle = std::thread::spawn(move || {
        let _ = webhook_server::run_webhook_server(&cfg, tx, shutdown_clone);
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    println!("   Server started on 127.0.0.1:{port}");

    send_test_webhook(port);
    match rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(ev) => {
            println!("   Received event: type={}", ev.event_type);
            for (k, v) in &ev.payload {
                println!("     {k}: {v}");
            }
        }
        Err(_) => println!("   (no event received — timeout)"),
    }

    shutdown.store(true, Ordering::Relaxed);
    let _ = handle.join();
    println!("   Server stopped.");
}

fn main() {
    println!("=== Webhook Event Source & Server (FJ-3104 / FJ-3105) ===\n");
    let config = WebhookConfig::default();
    demo_default_config(&config);
    let good_req = demo_request_validation(&config);
    demo_hmac_verification();
    demo_payload_and_event(&good_req);
    demo_webhook_server();
    println!("\nDone.");
}
