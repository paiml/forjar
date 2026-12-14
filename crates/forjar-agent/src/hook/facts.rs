//! Writes command facts as N-Triples for `pv shape-validate`.

use super::shell::CommandFact;
use std::fmt::Write;

/// Namespace of the agent-hook vocabulary the example shapes target.
pub const NS: &str = "https://forjar.dev/agent/v1#";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";

/// Renders one `ShellCommand` node per fact. Node IRIs are numbered by position.
pub fn to_ntriples(facts: &[CommandFact]) -> String {
    let mut out = String::new();
    for (n, fact) in facts.iter().enumerate() {
        let node = format!("<urn:forjar:agent:cmd:{n}>");
        let _ = writeln!(out, "{node} <{RDF_TYPE}> <{NS}ShellCommand> .");
        let _ = writeln!(
            out,
            "{node} <{NS}program> \"{}\" .",
            escape_literal(&fact.program)
        );
        if let Some(sub) = &fact.subcommand {
            let _ = writeln!(out, "{node} <{NS}subcommand> \"{}\" .", escape_literal(sub));
        }
        if fact.forced {
            let _ = writeln!(out, "{node} <{NS}forced> \"true\" .");
        }
    }
    out
}

/// Escapes a string for use inside an N-Triples double-quoted literal.
pub fn escape_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{escape_literal, to_ntriples};
    use crate::hook::shell::CommandFact;

    fn fact(program: &str, sub: Option<&str>, forced: bool) -> CommandFact {
        CommandFact {
            program: program.to_string(),
            subcommand: sub.map(str::to_string),
            forced,
        }
    }

    #[test]
    fn forced_push_writes_forced_true() {
        let nt = to_ntriples(&[fact("git", Some("push"), true)]);
        assert!(
            nt.contains("<urn:forjar:agent:cmd:0> <https://forjar.dev/agent/v1#program> \"git\" .")
        );
        assert!(nt.contains("<https://forjar.dev/agent/v1#subcommand> \"push\" ."));
        assert!(nt.contains("<https://forjar.dev/agent/v1#forced> \"true\" ."));
    }

    #[test]
    fn unforced_command_omits_forced() {
        let nt = to_ntriples(&[fact("ls", None, false)]);
        assert!(!nt.contains("forced"));
        assert!(!nt.contains("subcommand"));
    }

    #[test]
    fn one_node_per_fact() {
        let nt = to_ntriples(&[fact("ls", None, false), fact("git", Some("status"), false)]);
        assert!(nt.contains("<urn:forjar:agent:cmd:0>"));
        assert!(nt.contains("<urn:forjar:agent:cmd:1>"));
        assert_eq!(nt.matches("ShellCommand> .").count(), 2);
    }

    #[test]
    fn no_facts_writes_nothing() {
        assert_eq!(to_ntriples(&[]), "");
    }

    #[test]
    fn literal_escapes_quotes_and_backslashes() {
        assert_eq!(escape_literal(r#"a"b\c"#), r#"a\"b\\c"#);
    }

    #[test]
    fn literal_escapes_newlines_and_controls() {
        assert_eq!(escape_literal("a\nb\rc\td"), "a\\nb\\rc\\td");
        assert_eq!(escape_literal("a\u{1}b"), "a\\u0001b");
        assert_eq!(escape_literal("a\u{7f}b"), "a\\u007Fb");
    }

    #[test]
    fn literal_keeps_non_ascii() {
        assert_eq!(escape_literal("café ✓"), "café ✓");
    }
}
