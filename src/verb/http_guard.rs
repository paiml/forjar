//! Who a request is meant for, asked once, before any route.
//!
//! A page can point its own host name at 127.0.0.1, so reaching the socket is
//! not enough: `Host` has to name this server, and any `Origin` has to be its own.

use std::net::{IpAddr, SocketAddr};

fn is_numeric_ip_shorthand(s: &str) -> bool {
    !s.is_empty()
        && s.split('.').all(|part| {
            !part.is_empty()
                && (part.bytes().all(|b| b.is_ascii_digit())
                    || part
                        .strip_prefix("0x")
                        .or_else(|| part.strip_prefix("0X"))
                        .is_some_and(|hex| {
                            !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
                        }))
        })
}

fn is_bind_hostname(bind: &str) -> bool {
    !bind.is_empty()
        && !bind.contains([':', '%', '[', ']'])
        && bind.parse::<IpAddr>().is_err()
        && !is_numeric_ip_shorthand(bind)
}

fn own_names(bind: &str, local: SocketAddr) -> Vec<String> {
    let canonical = local.ip().to_canonical();
    let ip = match canonical {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    };
    let mut names = vec![ip];
    if canonical.is_loopback() {
        names.push("localhost".to_string());
    }
    // --bind is taken only as a name: addresses (including scoped IPv6),
    // empty strings, and numeric shorthands ("0", "0.0", "0x0") are covered
    // by the dialled socket IP.
    if is_bind_hostname(bind) {
        names.push(bind.to_string());
    }
    names
}

fn strip_own_port<'a>(authority: &'a str, port: &str) -> &'a str {
    authority.strip_suffix(port).unwrap_or(authority)
}

fn authority_is_own(authority: &str, names: &[String], port: &str) -> bool {
    let host = strip_own_port(authority, port);
    names.iter().any(|n| n.eq_ignore_ascii_case(host))
}

fn header_values<'a>(headers: &'a [(String, String)], key: &str) -> Vec<&'a str> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
        .collect()
}

fn origin_is_own(
    headers: &[(String, String)],
    host_only: &str,
    names: &[String],
    port: &str,
    local_port: u16,
) -> bool {
    match header_values(headers, "origin")[..] {
        [] => true,
        // Without a port an origin means port 80, so only that server may see none.
        // Origin's host must also match Host's host (a same-origin request never mixes them).
        [origin] => origin.strip_prefix("http://").is_some_and(|a| {
            authority_is_own(a, names, port)
                && strip_own_port(a, port).eq_ignore_ascii_case(host_only)
                && (local_port == 80 || a.ends_with(port))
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
    let Some(host_only) = (match header_values(headers, "host")[..] {
        [host] if authority_is_own(host, &names, &port) => Some(strip_own_port(host, &port)),
        _ => None,
    }) else {
        return false;
    };
    let page_is_own = origin_is_own(headers, host_only, &names, &port, local.port());
    // An absolute or scheme-relative target names a host of its own, which would override `Host`.
    target.starts_with('/') && !target.starts_with("//") && page_is_own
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
        for yes in "localhost LocalHost:8737 127.0.0.1:8737".split(' ') {
            assert!(host(yes, "127.0.0.1", local), "{yes}");
        }
        assert!(host("[::1]:8737", "::1", "[::1]:8737"));
        assert!(!host("[::1]:8737", "127.0.0.1", local));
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
        for bind in ["[::]", "::", "0.0.0.0", "::1", "0", "0.0", "0x0", ""] {
            assert!(!host(bind, bind, local), "{bind}");
            assert!(!host(&format!("{bind}:8737"), bind, local), "{bind}:8737");
        }
        assert!(!host("[::%0]:8737", "[::%0]", "[::1]:8737"));
        assert!(!host("fe80::1%eth0:8737", "fe80::1%eth0", "[fe80::1]:8737"));
        assert!(host("[fe80::1]:8737", "fe80::1%eth0", "[fe80::1]:8737"));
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
        assert!(!page(&["http://evil.example:8737", own], "127.0.0.1:8737"));
        assert!(!page(&[own, own], "127.0.0.1:8737"));
    }

    #[test]
    fn cross_origin_mismatch_and_mixed_case_origin_are_refused() {
        let check = |target: &str, headers: &[(&str, &str)], bind: &str, local: &str| {
            let owned: Vec<(String, String)> = headers
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect();
            local
                .parse()
                .is_ok_and(|addr| admits(target, &owned, bind, addr))
        };
        assert!(!check(
            "/healthz",
            &[
                ("host", "192.0.2.7:8737"),
                ("origin", "http://localhost:8737")
            ],
            "192.0.2.7",
            "192.0.2.7:8737",
        ));
        assert!(!check(
            "/healthz",
            &[("host", "127.0.0.1:8737"), ("origin", "http://[::1]:8737")],
            "127.0.0.1",
            "127.0.0.1:8737",
        ));
        assert!(!check(
            "/healthz",
            &[
                ("host", "127.0.0.1:8737"),
                ("origin", "http://localhost:8737")
            ],
            "127.0.0.1",
            "127.0.0.1:8737",
        ));
        assert!(!check(
            "/healthz",
            &[
                ("host", "box.test:8737"),
                ("origin", "http://192.0.2.7:8737")
            ],
            "box.test",
            "192.0.2.7:8737",
        ));
        assert!(!check(
            "/healthz",
            &[("host", "localhost:8737")],
            "192.0.2.7",
            "192.0.2.7:8737",
        ));
        assert!(!check(
            "/healthz",
            &[
                ("host", "localhost:8737"),
                ("origin", "http://localhost:8737"),
            ],
            "0.0.0.0",
            "192.0.2.7:8737",
        ));
        assert!(!check(
            "/healthz",
            &[
                ("host", "localhost:8737"),
                ("Origin", "http://evil.example:8737"),
            ],
            "127.0.0.1",
            "127.0.0.1:8737",
        ));
        assert!(check(
            "/healthz",
            &[
                ("Host", "localhost:8737"),
                ("Origin", "http://localhost:8737"),
            ],
            "127.0.0.1",
            "127.0.0.1:8737",
        ));
        assert!(!check(
            "//evil.example/healthz",
            &[("host", "localhost:8737")],
            "127.0.0.1",
            "127.0.0.1:8737",
        ));
    }
}
