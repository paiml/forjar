//! `forjar agent-hook <event>`: reads one tool-call event on stdin, judges it
//! against the shapes in `--shapes`, and exits with the verdict code.

use super::commands::AgentHookArgs;
use forjar_agent::hook::{judge, NOT_MEASURED};
use std::io::Read;

/// Runs the hook. Never returns: the process exits with the verdict code so
/// that the code, not an error string, is what the caller sees.
pub(crate) fn dispatch_agent_hook(args: AgentHookArgs) -> Result<(), String> {
    let mut event = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut event) {
        eprintln!("forjar agent-hook {}: cannot read stdin: {e}", args.event);
        std::process::exit(NOT_MEASURED);
    }
    let verdict = judge(&event, &args.shapes, &args.pv);
    eprintln!(
        "forjar agent-hook {}: exit {} ({})",
        args.event, verdict.code, verdict.reason
    );
    std::process::exit(verdict.code);
}
