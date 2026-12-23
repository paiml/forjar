//! `forjar permission-deny`: refuse Claude Code's PermissionRequest event for the Bash tool.
//!
//! It can refuse or say nothing. [`Answer`] has no value for an approval, and no flag, variable or
//! input adds one: `contracts/permission-deny-v1.yaml`.

use super::commands::PermissionDenyArgs;
use crate::core::error::ForjarError;
use crate::tripwire::eventlog::now_iso8601;
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;

/// Everything the command can print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    Deny,
    Nothing,
}

impl Answer {
    pub(super) const fn text(self) -> &'static str {
        match self {
            Self::Deny => concat!(
                r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","#,
                r#""message":"refused, nobody is here to answer; write one plain command with full paths"}}}"#,
                "\n"
            ),
            Self::Nothing => "",
        }
    }
}

/// The largest event that is read; a larger one is refused.
const MAX_EVENT: u64 = 4 * 1024 * 1024;
const MAX_LOGGED: usize = 80;

pub(crate) fn cmd_permission_deny(args: &PermissionDenyArgs) -> Result<(), ForjarError> {
    answer(io::stdin().lock(), &mut io::stdout().lock(), |event| {
        log_refusal(args, event);
    })
}

/// Print and flush the answer, and only then hand a refused event to `log`.
pub(super) fn answer(
    input: impl Read,
    out: &mut impl Write,
    log: impl FnOnce(&Value),
) -> Result<(), ForjarError> {
    let event = read_event(input).unwrap_or(Value::Null);
    let decision = judge(&event);
    out.write_all(decision.text().as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| ForjarError::other(format!("permission-deny: answer not printed: {e}")))?;
    if decision == Answer::Deny {
        log(&event);
    }
    Ok(())
}

/// The event, or `None` when it was not read to its end, is over the limit or is not JSON.
fn read_event(input: impl Read) -> Option<Value> {
    let mut bytes = Vec::new();
    // One byte over the limit tells a larger event from one of exactly the limit.
    let read = input.take(MAX_EVENT + 1).read_to_end(&mut bytes).ok()?;
    let is_whole = read as u64 <= MAX_EVENT;
    is_whole.then(|| serde_json::from_slice(&bytes).ok())?
}

/// Silence needs an event that names another hook event or another tool; the rest is refused.
fn judge(event: &Value) -> Answer {
    let is_other = |key: &str, ours: &str| event[key].as_str().is_some_and(|v| v != ours);
    if is_other("hook_event_name", "PermissionRequest") || is_other("tool_name", "Bash") {
        Answer::Nothing
    } else {
        Answer::Deny
    }
}

/// A log that cannot be written is reported on stderr; the answer is already out.
pub(super) fn log_refusal(args: &PermissionDenyArgs, event: &Value) {
    let Some(path) = &args.log else { return };
    if let Err(e) = append_line(path, &log_line(args.label.as_deref(), event)) {
        let _ = writeln!(io::stderr(), "permission-deny: not logged: {e}");
    }
}

pub(super) fn log_line(label: Option<&str>, event: &Value) -> String {
    let no_agent = if event.is_object() { "main" } else { "unknown" };
    let session = label.or(event["session_id"].as_str()).unwrap_or("unknown");
    let command = event["tool_input"]["command"].as_str().unwrap_or("unknown");
    let line = json!({
        "ts": now_iso8601(),
        "session": first_chars(session),
        "agent": first_chars(event["agent_id"].as_str().unwrap_or(no_agent)),
        "command": first_chars(&without_arguments(command)),
    });
    format!("{line}\n")
}

fn first_chars(text: &str) -> String {
    text.chars().take(MAX_LOGGED).collect()
}

/// The first word of `command`, then ` ***` when anything follows it. An argument can be a secret of
/// any shape, so none is kept. A first word that is not a plain name, such as `TOKEN=x`, is hidden too.
fn without_arguments(command: &str) -> String {
    let mut words = command.split_ascii_whitespace();
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "_./-".contains(c);
    let name = words
        .next()
        .filter(|w| !w.starts_with('-') && w.chars().all(is_plain));
    let rest = words.next().map_or("", |_| " ***");
    name.map_or_else(|| "***".to_string(), |name| format!("{name}{rest}"))
}

/// Append to a regular file with mode 0600, without waiting on a pipe or following a symlink.
pub(super) fn append_line(path: &Path, line: &str) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use nix::fcntl::OFlag;
        use std::os::unix::fs::OpenOptionsExt;
        let flags = OFlag::O_NONBLOCK | OFlag::O_NOFOLLOW;
        options.mode(0o600).custom_flags(flags.bits());
    }
    let mut file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("the log is not a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(line.as_bytes())
}
