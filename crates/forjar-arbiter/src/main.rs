//! forjar-arbiter command line:
//! `board (--demo | --arbiter-state DIR) [--port N] [--page DIR]`,
//! `merges --repo OWNER/NAME` and `mains --repo OWNER/NAME`.
//! `board --arbiter-state` takes `--repo OWNER/NAME[=FILE[@clock]#JOB[#JOB...]]`,
//! up to 16 times.
//! DIR of `--arbiter-state` is the folder that holds `runners.json` and `prs.json`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let args: Result<Vec<String>, _> = std::env::args_os()
        .skip(1)
        .map(std::ffi::OsString::into_string)
        .collect();
    let code = match args {
        Ok(args) => run(&args),
        Err(_) => usage("an argument is not UTF-8"),
    };
    std::process::exit(code);
}

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

#[cfg(not(target_arch = "wasm32"))]
fn run(args: &[String]) -> i32 {
    if let Some((word @ ("merges" | "mains"), rest)) =
        args.split_first().map(|(c, r)| (c.as_str(), r))
    {
        return one_repo(word, rest);
    }
    let (args, specs) = take_repos(args);
    // A final `--page DIR` is taken off; anywhere else it stays and is refused.
    let (rest, page) = match args.as_slice() {
        [rest @ .., flag, dir] if flag == "--page" => (rest, Some(std::path::Path::new(dir))),
        _ => (args.as_slice(), None),
    };
    // An empty DIR would join to the bare names, in whatever folder this is.
    if page.is_some_and(|dir| dir.as_os_str().is_empty()) {
        return usage("--page needs a folder");
    }
    match (parse(rest), forjar_arbiter::github::repos(&specs)) {
        (Ok((None, _)), _) if !specs.is_empty() => usage("--repo needs --arbiter-state"),
        (Ok((state, port)), Ok(repos)) => serve(port, page, state, repos),
        (Err(msg), _) | (_, Err(msg)) => usage(&msg),
    }
}

/// Every `--repo NAME` pair taken off; a `--repo` with nothing after it stays and is refused.
#[cfg(not(target_arch = "wasm32"))]
fn take_repos(args: &[String]) -> (Vec<String>, Vec<String>) {
    let (mut rest, mut specs) = (Vec::new(), Vec::new());
    let mut args = args.iter().peekable();
    while let Some(arg) = args.next() {
        match args.next_if(|_| arg == "--repo") {
            Some(spec) => specs.push(spec.clone()),
            None => rest.push(arg.clone()),
        }
    }
    (rest, specs)
}

#[cfg(not(target_arch = "wasm32"))]
fn usage(why: &str) -> i32 {
    eprintln!("forjar-arbiter: {why}\nusage: forjar-arbiter board (--demo | --arbiter-state DIR) [--port N] [--page DIR] | (merges | mains) --repo OWNER/NAME\nboard --repo takes OWNER/NAME[=FILE[@clock]#JOB[#JOB...]], the full-run workflow and its jobs\nDIR of --arbiter-state holds runners.json and prs.json");
    2
}

/// Reads the page's files, then serves. A refused file ends the run before anything is bound.
#[cfg(not(target_arch = "wasm32"))]
fn serve(
    port: u16,
    page: Option<&std::path::Path>,
    state: Option<PathBuf>,
    repos: Vec<forjar_arbiter::github::Repo>,
) -> i32 {
    let assets = match page.map(forjar_arbiter::assets::load).transpose() {
        Ok(assets) => assets,
        Err(e) => {
            eprintln!("forjar-arbiter: cannot read the page: {e}");
            return 1;
        }
    };
    // Said once: the file may come later, and until then the feed says not measured.
    for why in state
        .iter()
        .flat_map(|dir| forjar_arbiter::arbiter::unreadable(dir))
    {
        eprintln!("forjar-arbiter: cannot read {why}");
    }
    let Err(e) = forjar_arbiter::server::run(port, assets, state, repos);
    eprintln!("forjar-arbiter: cannot serve on 127.0.0.1:{port}: {e}");
    1
}

/// Prints one repository's merges of the last hour, or the state of its main, as `word`
/// asks: 0 when measured, else 1.
#[cfg(not(target_arch = "wasm32"))]
fn one_repo(word: &str, args: &[String]) -> i32 {
    use forjar_arbiter::github::{report, report_main};
    let repo = match args {
        [flag, spec] if flag == "--repo" => forjar_arbiter::github::repo(spec),
        _ => Err(format!("{word} needs exactly one --repo OWNER/NAME")),
    };
    match repo {
        Ok(repo) if word == "mains" => report_main(&repo),
        Ok(repo) => report(&repo),
        Err(msg) => usage(&msg),
    }
}

#[cfg(not(target_arch = "wasm32"))]
const DEFAULT_PORT: u16 = 8787;

/// The state folder, `None` for the demo, and the port.
#[cfg(not(target_arch = "wasm32"))]
type Board = (Option<PathBuf>, u16);

#[cfg(not(target_arch = "wasm32"))]
fn parse(args: &[String]) -> Result<Board, String> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let (state, rest) = match refs.as_slice() {
        ["board", "--demo", rest @ ..] => (None, rest),
        // An empty DIR would join to the bare file name, in whatever folder this is.
        ["board", "--arbiter-state", "", ..] => return Err("--arbiter-state needs a folder".into()),
        // Most likely the folder was left out and the next option taken for it.
        ["board", "--arbiter-state", dir, ..] if dir.starts_with("--") => {
            return Err(format!(
                "--arbiter-state needs a folder, not {dir}; write ./{dir} for a folder of that name"
            ))
        }
        ["board", "--arbiter-state", dir, rest @ ..] => (Some(PathBuf::from(dir)), rest),
        ["board", ..] => return Err("use exactly one of --demo and --arbiter-state DIR".into()),
        _ => return Err("unknown arguments".into()),
    };
    match rest {
        [] => Ok((state, DEFAULT_PORT)),
        ["--port", n] => Ok((state, chosen_port(n)?)),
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
#[path = "main/tests.rs"]
mod tests;
