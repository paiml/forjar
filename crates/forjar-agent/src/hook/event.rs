//! Reads one agent tool-call event (JSON on stdin) and extracts the Bash command.

use serde_json::Value;

/// Returns `Ok(Some(command))` for a Bash tool call with a non-empty command,
/// `Ok(None)` for any other tool or an empty command, and `Err` for input that
/// cannot be read as an event at all.
pub fn bash_command(json: &str) -> Result<Option<String>, String> {
    let event: Value =
        serde_json::from_str(json).map_err(|e| format!("malformed event JSON: {e}"))?;
    if event.get("tool_name").and_then(Value::as_str) != Some("Bash") {
        return Ok(None);
    }
    let raw = event
        .get("tool_input")
        .and_then(|input| input.get("command"))
        .ok_or_else(|| "tool_input.command is missing".to_string())?;
    let command = raw
        .as_str()
        .ok_or_else(|| "tool_input.command is not a string".to_string())?;
    if command.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(command.to_string()))
}

#[cfg(test)]
mod tests {
    use super::bash_command;

    #[test]
    fn bash_event_yields_command() {
        let json = r#"{"tool_name":"Bash","tool_input":{"command":"git push origin main"}}"#;
        assert_eq!(
            bash_command(json),
            Ok(Some("git push origin main".to_string()))
        );
    }

    #[test]
    fn other_tool_is_not_judged() {
        let json = r#"{"tool_name":"Edit","tool_input":{"file_path":"x"}}"#;
        assert_eq!(bash_command(json), Ok(None));
    }

    #[test]
    fn empty_command_is_not_judged() {
        let json = r#"{"tool_name":"Bash","tool_input":{"command":"  "}}"#;
        assert_eq!(bash_command(json), Ok(None));
    }

    #[test]
    fn malformed_json_is_an_error() {
        assert!(bash_command("{not json").is_err());
    }

    #[test]
    fn missing_command_is_an_error() {
        let json = r#"{"tool_name":"Bash","tool_input":{}}"#;
        assert!(bash_command(json).is_err());
    }

    #[test]
    fn non_string_command_is_an_error() {
        let json = r#"{"tool_name":"Bash","tool_input":{"command":["git"]}}"#;
        assert!(bash_command(json).is_err());
    }
}
