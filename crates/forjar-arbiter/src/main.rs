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
        ["board", "--demo", "--port", n] => n.parse().map_err(|_| format!("bad port: {n}")),
        ["board", ..] if !refs.contains(&"--demo") => {
            Err("only the demo exists so far: use board --demo".into())
        }
        _ => Err("unknown arguments".into()),
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #[test]
    fn the_default_port_is_8787() {
        let args = ["board".to_string(), "--demo".to_string()];
        assert_eq!(super::parse(&args), Ok(8787));
    }
}
