//! What the page may run: our one loader, under a policy that allows nothing else.

use forjar_arbiter::assets::{CSP, HTML, LOADER};
mod page_ask;
use page_ask::ask;
use std::io::Write;
use std::process::{Command, Stdio};

/// The one script text the page may hold: import the generated module and call its `init`.
const OUR_SCRIPT: &str = "import init from \"./board.js\"; init();";

/// What is wrong with `html` as the board's page; `None` when it may be served.
fn fault(html: &str) -> Option<&'static str> {
    let lower = html.to_ascii_lowercase();
    let ours = format!("<script type=\"module\">{OUR_SCRIPT}</script>");
    // HTML also allows a form feed between attributes, and space around '='.
    let joined = lower
        .replace('\u{c}', " ")
        .split('=')
        .map(str::trim_ascii)
        .collect::<Vec<_>>()
        .join("=");
    let handler = joined
        .split([' ', '\t', '\r', '\n', '/', '"', '\''])
        .any(|w| {
            w.split_once('=')
                .is_some_and(|(name, _)| name.starts_with("on"))
        });
    if lower.matches("<script").count() != 1 || !html.contains(&ours) {
        Some("another script")
    } else if handler || lower.contains("javascript:") {
        Some("script in an attribute")
    } else if ["<iframe", "<object", "<embed", "<audio", "<video", "http"]
        .iter()
        .any(|w| lower.contains(w))
    {
        Some("another source")
    } else {
        None
    }
}

#[test]
fn the_page_has_our_loader_and_no_other_script() {
    assert_eq!(fault(HTML), None, "{HTML}");
    assert!(HTML.contains("<canvas id=\"board\""), "{HTML}");
    let icon = "<link rel=\"icon\" href=\"data:,\">";
    assert!(HTML.contains(icon), "{HTML}");
    assert_eq!(HTML.matches("<link").count(), 1, "{HTML}");
}

#[test]
fn planted_scripts_are_found() {
    let planted = [
        "<script>alert(1)</script>",
        "<SCRIPT src=\"/x.js\"></SCRIPT>",
        "<body onload=\"go()\">",
        "<img src=x onerror=go()>",
        "<svg/onload=go()>",
        "<body onload = \"go()\">",
        "<body onload\n=\"go()\">",
        "<img src=x\u{c}onerror=go()>",
        "<a href=\"javascript:go()\">x</a>",
        "<iframe src=\"/x\"></iframe>",
        "<audio autoplay></audio>",
        "<link rel=\"stylesheet\" href=\"https://evil.example/a.css\">",
    ];
    for extra in planted {
        assert!(fault(&format!("{HTML}{extra}")).is_some(), "{extra}");
    }
    for other in ["init(); go();", "init().then(w => w.main(0, 0));", "init()"] {
        let changed = HTML.replace("init();", other);
        assert_ne!(changed, HTML, "{other}");
        assert!(fault(&changed).is_some(), "{changed}");
    }
}

/// The bytes of standard base64.
fn unbase64(text: &str) -> Vec<u8> {
    const SET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut bits, mut held, mut out) = (0u32, 0u32, Vec::new());
    for c in text.bytes().filter(|&c| c != b'=') {
        let v = SET.iter().position(|&s| s == c).expect("base64");
        bits = (bits << 6) | u32::try_from(v).expect("six bits");
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    out
}

/// The hash is written by hand in the source, so it is computed here from the served page.
#[test]
fn the_policy_hash_is_that_of_the_loader() {
    let (head, body) = ask(true, "GET", "/");
    let page = String::from_utf8(body).expect("text");
    let loader = page
        .split_once("<script type=\"module\">")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .expect("the page has its loader")
        .0;
    assert_eq!(loader, OUR_SCRIPT);
    assert_eq!(LOADER, OUR_SCRIPT);
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("sha256sum runs");
    let mut pipe = child.stdin.take().expect("stdin");
    pipe.write_all(loader.as_bytes()).expect("write");
    drop(pipe);
    let out = child.wait_with_output().expect("sha256sum ends");
    let hex = String::from_utf8(out.stdout).expect("text");
    let want: Vec<u8> = (0..32)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex"))
        .collect();
    let hash = head
        .split_once("'sha256-")
        .and_then(|(_, rest)| rest.split_once('\''))
        .expect("the policy names a hash")
        .0;
    assert_eq!(unbase64(hash), want);
}

#[test]
fn the_policy_allows_our_script_and_wasm_only() {
    let parts: Vec<&str> = CSP.split("; ").collect();
    assert!(parts.contains(&"default-src 'none'"), "{CSP}");
    assert!(parts.contains(&"connect-src 'self'"), "{CSP}");
    assert!(parts.contains(&"base-uri 'none'"), "{CSP}");
    assert!(parts.contains(&"form-action 'none'"), "{CSP}");
    assert!(parts.contains(&"frame-ancestors 'none'"), "{CSP}");
    assert!(parts.contains(&"img-src data:"), "{CSP}");
    assert_eq!(CSP.matches("data:").count(), 1, "{CSP}");
    assert_eq!(parts.len(), 7, "{CSP}");
    let script = parts
        .iter()
        .find_map(|p| p.strip_prefix("script-src "))
        .expect("script-src");
    let sources: Vec<&str> = script.split(' ').collect();
    assert_eq!(sources.len(), 3, "{script}");
    assert!(sources.contains(&"'self'"), "{script}");
    assert!(sources.contains(&"'wasm-unsafe-eval'"), "{script}");
    assert!(sources[1].starts_with("'sha256-"), "{script}");
}
