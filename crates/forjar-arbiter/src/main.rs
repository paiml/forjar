//! forjar-arbiter command line: `board --demo [--port N]`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match parse(&args) {
        Ok(port) => match forjar_arbiter::server::run(port) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("forjar-arbiter: cannot serve on 127.0.0.1:{port}: {e}");
                1
            }
        },
        Err(msg) => {
            eprintln!("forjar-arbiter: {msg}\nusage: forjar-arbiter board --demo [--port N]");
            2
        }
    };
    std::process::exit(code);
}

#[cfg(not(target_arch = "wasm32"))]
const DEFAULT_PORT: u16 = 8787;

#[cfg(not(target_arch = "wasm32"))]
fn parse(args: &[String]) -> Result<u16, String> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    match refs.as_slice() {
        ["board", "--demo"] => Ok(DEFAULT_PORT),
        ["board", "--demo", "--port", n] => chosen_port(n),
        ["board", ..] if !refs.contains(&"--demo") => {
            Err("only the demo exists so far: use board --demo".into())
        }
        _ => Err("unknown arguments".into()),
    }
}

/// Ports 1 to 1023 are refused: on port 80 a browser leaves the port out of `Host`, and the
/// board would answer 403.
#[cfg(not(target_arch = "wasm32"))]
fn chosen_port(text: &str) -> Result<u16, String> {
    let port: u16 = text.parse().map_err(|_| format!("bad port: {text}"))?;
    if (1..1024).contains(&port) {
        return Err(format!("bad port: {text}; use 0 or 1024 and up"));
    }
    Ok(port)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #[test]
    fn the_default_port_is_8787() {
        let args = ["board".to_string(), "--demo".to_string()];
        assert_eq!(super::parse(&args), Ok(8787));
    }

    fn port(n: &str) -> Result<u16, String> {
        let args = ["board", "--demo", "--port", n].map(String::from);
        super::parse(&args)
    }

    #[test]
    fn ports_below_1024_are_refused() {
        for n in ["1", "80", "1023"] {
            let said = port(n).expect_err(n);
            assert!(said.contains("0 or 1024 and up"), "{said}");
        }
        assert_eq!(port("0"), Ok(0));
        assert_eq!(port("1024"), Ok(1024));
    }
}
