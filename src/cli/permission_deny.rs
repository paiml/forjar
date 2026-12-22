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

/// A larger event is cut here, does not parse, and is refused.
const MAX_EVENT: u64 = 4 * 1024 * 1024;
const MAX_LOGGED: usize = 80;

/// The first match and all that follows it stay out of the log. A secret without any of these
/// shapes cannot be told from an ordinary word.
const SECRET: &str = concat!(
    // A command that feeds a secret to a program: hidden from its start.
    r"(?is)^.*(?:--password-stdin|--with-token|--passphrase-fd|\bchpasswd|\bhtpasswd)",
    // NAME=value, "name": "value", Name: value, and "--name value".
    r#"|(?:pass|pwd|secret|token|key|credential|auth|cookie|signature|\bsig|_pat)[\w-]*["'\\]*\s*[=:]"#,
    r"|(?:pass(?:word|wd|phrase|code)?|-pwd|secret|token|[_-]key|credentials?|bearer)[\s\\]+\S",
    // Logins in a URL or an option.
    r"|://[^\s/@]+@|://[^\s@:]*:[^\s@]*@|\s(?:-u|--user|--proxy-user)[\s=]*[^\s:]+:",
    r"|\b(?:mysql\w*|mariadb\w*|mongo\w*|redis-cli|sshpass|7z|zip|ldap\w+|login)\b.*?\s-[apw]",
    // Well-known token prefixes, then any long opaque run.
    r"|\bgh[a-z]_|github_pat_|glpat-|\bxox[a-z]-|\bsk-|\b[rs]k_(?:live|test)_|\bA[KS]IA|\bAIza|\beyJ",
    r"|\bhf_|\bnpm_|\bpypi-|AGE-SECRET-KEY|-----BEGIN|hooks\.slack\.com|/webhooks?/",
    r"|[\w+=-]{32,}",
);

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
    let mut bytes = Vec::new();
    // What a failed read leaves behind does not parse, and is refused.
    let _ = input.take(MAX_EVENT).read_to_end(&mut bytes);
    let event = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let decision = judge(&event);
    out.write_all(decision.text().as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| ForjarError::other(format!("permission-deny: answer not printed: {e}")))?;
    if decision == Answer::Deny {
        log(&event);
    }
    Ok(())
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
        "command": first_chars(&cut_at_secret(command, SECRET)),
    });
    format!("{line}\n")
}

fn first_chars(text: &str) -> String {
    text.chars().take(MAX_LOGGED).collect()
}

/// `text` up to the first match of `pattern`. A pattern that does not compile hides all of it.
pub(super) fn cut_at_secret(text: &str, pattern: &str) -> String {
    let start = regex::Regex::new(pattern).map_or(Some(0), |re| re.find(text).map(|m| m.start()));
    start.map_or_else(|| text.to_string(), |at| format!("{}***", &text[..at]))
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
