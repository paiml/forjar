//! Who a request is meant for, asked once, before any route.
//!
//! A page can point its own host name at 127.0.0.1, so reaching the socket is
//! not enough: `Host` has to name this server, and any `Origin` has to be its own.

use std::net::{IpAddr, SocketAddr};

fn own_names(bind: &str, local: SocketAddr) -> Vec<String> {
    let ip = match local.ip().to_canonical() {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    };
    let mut names = vec![
        "localhost".to_string(),
        "127.0.0.1".to_string(),
        "[::1]".to_string(),
        ip,
    ];
    // --bind is taken only as a name: an address is covered by the one the
    // connection arrived on, and "0" is the wildcard in a form that does not parse.
    let bare = bind.trim_matches(['[', ']']);
    if bare.parse::<IpAddr>().is_err() && bare != "0" {
        names.push(bind.to_string());
    }
    names
}

fn authority_is_own(authority: &str, names: &[String], port: &str) -> bool {
    let authority = authority.to_ascii_lowercase();
    let host = authority.strip_suffix(port).unwrap_or(&authority);
    names.iter().any(|n| n.eq_ignore_ascii_case(host))
}

fn header_values<'a>(headers: &'a [(String, String)], key: &str) -> Vec<&'a str> {
    headers
        .iter()
        .filter(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
        .collect()
}

fn origin_is_own(
    headers: &[(String, String)],
    names: &[String],
    port: &str,
    local_port: u16,
) -> bool {
    match header_values(headers, "origin")[..] {
        [] => true,
        // Without a port an origin means port 80, so only that server may see none.
        [origin] => origin.strip_prefix("http://").is_some_and(|a| {
            authority_is_own(a, names, port) && (local_port == 80 || a.ends_with(port))
        }),
        _ => false,
    }
}

/// `bind` is the `--bind` value; `local` is the address this connection arrived
/// on, which under `0.0.0.0` or `::` is the one the client really dialled.
pub(super) fn admits(
    target: &str,
    headers: &[(String, String)],
    bind: &str,
    local: SocketAddr,
) -> bool {
    let names = own_names(bind, local);
    let port = format!(":{}", local.port());
    let host_is_own = matches!(
        header_values(headers, "host")[..],
        [host] if authority_is_own(host, &names, &port)
    );
    let page_is_own = origin_is_own(headers, &names, &port, local.port());
    // An absolute target names a host of its own, which would override `Host`.
    target.starts_with('/') && host_is_own && page_is_own
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(value: &str, bind: &str, local: &str) -> bool {
        let headers = [("host".to_string(), value.to_string())];
        local
            .parse()
            .is_ok_and(|local| admits("/healthz", &headers, bind, local))
    }

    #[test]
    fn only_this_servers_names_and_port_are_admitted() {
        let local = "127.0.0.1:8737";
        for yes in "localhost LocalHost:8737 127.0.0.1:8737 [::1]:8737".split(' ') {
            assert!(host(yes, "127.0.0.1", local), "{yes}");
        }
        let refused = "|localhost.|localhost:80|localhost:8737:8737|127.0.0.1.evil.example\
            |a@localhost|localhost evil.example|::1|[0:0:0:0:0:0:0:1]|0.0.0.0";
        for no in refused.split('|') {
            assert!(!host(no, "127.0.0.1", local), "{no}");
        }
    }

    #[test]
    fn another_address_admits_itself_and_a_wildcard_only_what_was_dialled() {
        assert!(host("192.0.2.7:8737", "192.0.2.7", "192.0.2.7:8737"));
        assert!(host("box.test", "box.test", "192.0.2.7:8737"));
        assert!(host("192.0.2.7", "0.0.0.0", "192.0.2.7:8737"));
        assert!(host("192.0.2.7", "::", "[::ffff:192.0.2.7]:8737"));
        assert!(host("[2001:db8::7]:8737", "::", "[2001:db8::7]:8737"));
        assert!(!host("192.0.2.8", "0.0.0.0", "192.0.2.7:8737"));
        assert!(!host("0.0.0.0:8737", "0.0.0.0", "127.0.0.1:8737"));
        assert!(!host("box.test", "0.0.0.0", "192.0.2.7:8737"));
    }

    #[test]
    fn a_bind_that_is_an_address_is_not_a_name_of_its_own() {
        let local = "127.0.0.1:8737";
        for bind in ["[::]", "::", "0.0.0.0", "::1", "0"] {
            assert!(!host(bind, bind, local), "{bind}");
            assert!(!host(&format!("{bind}:8737"), bind, local), "{bind}:8737");
        }
        assert!(host("box.test:8737", "box.test", local));
    }

    #[test]
    fn an_origin_may_leave_out_the_port_only_when_it_is_80() {
        let page = |origin: &str, local: &str| {
            let headers = [("host", "localhost"), ("origin", origin)]
                .map(|(k, v)| (k.to_string(), v.to_string()));
            local
                .parse()
                .is_ok_and(|local| admits("/healthz", &headers, "127.0.0.1", local))
        };
        assert!(page("http://localhost:8737", "127.0.0.1:8737"));
        assert!(!page("http://localhost", "127.0.0.1:8737"));
        assert!(!page("http://localhost:80", "127.0.0.1:8737"));
        assert!(page("http://localhost", "127.0.0.1:80"));
        assert!(page("http://localhost:80", "127.0.0.1:80"));
    }

    #[test]
    fn another_pages_origin_and_a_second_origin_are_refused() {
        let page = |origins: &[&str], local: &str| {
            let mut headers = vec![("host".to_string(), "localhost".to_string())];
            headers.extend(
                origins
                    .iter()
                    .map(|o| ("origin".to_string(), o.to_string())),
            );
            local
                .parse()
                .is_ok_and(|local| admits("/healthz", &headers, "127.0.0.1", local))
        };
        let own = "http://localhost:8737";
        assert!(page(&[own], "127.0.0.1:8737"));
        assert!(!page(&["http://evil.example:8737"], "127.0.0.1:8737"));
        assert!(!page(&["http://evil.example"], "127.0.0.1:80"));
        assert!(!page(&["https://localhost:8737"], "127.0.0.1:8737"));
        assert!(!page(&[own, "http://evil.example"], "127.0.0.1:8737"));
    }
}
