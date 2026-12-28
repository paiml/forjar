//! Forjar CLI — Rust-native Infrastructure as Code.

#[cfg(feature = "dhat-heap")]
#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

use clap::Parser;

#[derive(Parser, Debug)]
#[command(
    name = "forjar",
    version = concat!(env!("CARGO_PKG_VERSION"), " (", env!("FORJAR_GIT_SHA"), ")"),
    about = "Rust-native Infrastructure as Code — bare-metal first, BLAKE3 state, provenance tracing"
)]
struct Cli {
    /// Increase verbosity (-v info, -vv debug, -vvv trace)
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    verbose: u8,

    /// Disable colored output
    #[arg(long, global = true)]
    no_color: bool,

    #[command(subcommand)]
    command: forjar::cli::Commands,
}

/// FJ-2301: Structured exit codes.
///  0 — Success (all resources converged)
///  1 — General error (parse, validation, usage)
///  2 — Partial failure (some resources failed)
///  3 — Configuration error (invalid YAML, missing fields)
///  4 — Connection error (SSH, container transport)
///  5 — A saved `find` list that may not be used
/// 10 — Reserved (`ErrorClass::Drift`): nothing emits it. A `forjar drift`
///      verdict exits 1 on every run (PMAT-562); an unmeasured run exits 4.
///
/// The code comes from the error's CLASS — a variant of
/// `forjar::core::error::ErrorClass` — not from matching its text. `main` used
/// to substring-match the message, which sent every error whose prose merely
/// mentioned a transport out as 4 (retryable), including the deterministic I8
/// bashrs rejections that a retry can never fix. See `forjar::core::error`.
fn main() {
    abort_on_panic();
    #[cfg(feature = "dhat-heap")]
    let _profiler = dhat::Profiler::new_heap();

    let cli = Cli::try_parse_from(argv()).unwrap_or_else(exit_redacted);
    let no_color = cli.no_color || std::env::var("NO_COLOR").is_ok();
    if let Err(e) = forjar::cli::dispatch_classified(cli.command, cli.verbose, no_color) {
        eprintln!("error: {e}");
        std::process::exit(e.exit_code());
    }
}

/// `[profile.dev]` unwinds so dependencies compile once, but a panic in the
/// forjar binary must still stop the process as it does in release. A panic
/// that unwinds is caught by `join_wave_results` and recorded as a failed
/// resource while apply goes on and writes state. The hook runs the default
/// hook (the message), then aborts, which is what `panic = "abort"` does.
/// Release never compiles it, so release behaviour is unchanged.
#[cfg(panic = "unwind")]
fn abort_on_panic() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_hook(info);
        std::process::abort();
    }));
}

#[cfg(not(panic = "unwind"))]
fn abort_on_panic() {}

/// The arguments, without a leading default noun: `forjar host apply` is `forjar apply`.
fn argv() -> Vec<std::ffi::OsString> {
    forjar::cli::without_default_noun(std::env::args_os())
}

/// Exit on a usage error. clap quotes the offending argument in its message
/// and "tip" line; a secret can be that argument. So the whole secrets family
/// (subcommand word `secret*`), clap's built-in `help`, and an
/// InvalidSubcommand error with a later secrets word get a fixed message that
/// echoes nothing. Every other command keeps clap's own error.
fn exit_redacted(e: clap::Error) -> Cli {
    // args_os + lossy: `args()` panics on a non-UTF-8 value and prints it.
    let argv: Vec<String> = argv()
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    if e.use_stderr() && forjar::cli::argv_is_secrets_encrypt(&argv) {
        eprintln!(
            "error: invalid arguments for `forjar secrets encrypt` (not shown: it may hold a \
             secret). Usage: forjar secrets encrypt -r <RECIPIENT> [--from-file PATH]  \
             (plaintext is read from stdin)"
        );
        std::process::exit(2);
    }
    if e.use_stderr() && forjar::cli::argv_is_help(&argv) {
        eprintln!("error: invalid arguments for `forjar help` (not shown: it may hold a secret). See `forjar --help`");
        std::process::exit(2);
    }
    let hidden_subcommand = e.kind() == clap::error::ErrorKind::InvalidSubcommand
        && forjar::cli::argv_has_later_secrets_word(&argv);
    if e.use_stderr() && (hidden_subcommand || forjar::cli::argv_mentions_secrets(&argv)) {
        // A secret can be glued onto a subcommand word, which clap then quotes.
        eprintln!("error: invalid arguments for `forjar secrets` (not shown: it may hold a secret). See `forjar secrets --help`");
        std::process::exit(2);
    }
    e.exit()
}

#[cfg(test)]
mod tests {
    use super::abort_on_panic;

    /// Set on the re-executed child, so it runs only the panicking body.
    const CHILD_ENV: &str = "FORJAR_ABORT_ON_PANIC_CHILD";
    const TEST_PATH: &str = "tests::panic_in_the_binary_aborts_instead_of_unwinding";

    /// A debug panic must end the process by SIGABRT, as release does, so no
    /// caller can recover it. The child is this test binary re-run on this one
    /// test; the unit tests themselves must keep unwinding.
    #[cfg(unix)]
    #[test]
    fn panic_in_the_binary_aborts_instead_of_unwinding() {
        if std::env::var_os(CHILD_ENV).is_some() {
            abort_on_panic();
            panic!("injected panic");
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST_PATH, "--test-threads=1"])
            .env(CHILD_ENV, "1")
            .status()
            .unwrap();
        use std::os::unix::process::ExitStatusExt;
        // SIGABRT is 6 on Linux and macOS. An unwinding panic exits 101.
        assert_eq!(
            status.signal(),
            Some(6),
            "child should abort on panic, got {status:?}"
        );
    }
}
