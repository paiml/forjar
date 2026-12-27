//! `forjar surface`: every command this binary has, and where it can be reached.
//!
//! The rows are `verb::partition`, whose tests hold it equal to the live clap
//! tree in both directions, so a command can be neither missing nor invented.

use super::commands::{PrintFormat, SurfaceArgs};
use crate::core::error::ForjarError;
use crate::verb::intent;
use crate::verb::partition::{partition, Bucket, Leaf};
use serde_json::{json, Value};
use std::ffi::OsString;

/// `(where it can be reached, status, the reason or ticket)` of one bucket.
fn reach(bucket: &Bucket) -> (&'static [&'static str], &'static str, Option<&'static str>) {
    match bucket {
        Bucket::Unified => (&["cli", "mcp", "http"], "unified", None),
        Bucket::CliOnly(why) => (&["cli"], "cli-only", Some(why)),
        Bucket::Pending(ticket) => (&["cli"], "pending", Some(ticket)),
    }
}

/// The noun a bare command acts on: `forjar host apply` is `forjar apply`.
const DEFAULT_NOUN: &str = "host";

/// A nested command names its noun; every other one acts on the host.
fn noun(leaf: &Leaf) -> &'static str {
    match leaf.path {
        [noun, _, ..] => noun,
        _ => DEFAULT_NOUN,
    }
}

fn intent_name(leaf: &Leaf) -> &'static str {
    intent::of(leaf.path).map_or("undeclared", intent::Intent::name)
}

/// The arguments with a leading default noun taken out. Only the first word is
/// looked at, so `forjar exec host` keeps its machine.
pub fn without_default_noun(args: impl Iterator<Item = OsString>) -> Vec<OsString> {
    let mut args: Vec<OsString> = args.collect();
    let flag = |a: &OsString| a.to_string_lossy().starts_with('-');
    let word = args.iter().skip(1).position(|a| !flag(a)).map(|i| i + 1);
    if let Some(i) = word.filter(|i| args[*i] == DEFAULT_NOUN) {
        args.remove(i);
    }
    args
}

fn row(leaf: &Leaf) -> Value {
    let (transports, status, note) = reach(&leaf.bucket);
    json!({
        "command": leaf.path.join(" "),
        "noun": noun(leaf),
        "intent": intent_name(leaf),
        "transports": transports,
        "status": status,
        "note": note,
    })
}

fn line(leaf: &Leaf) -> String {
    let (transports, status, note) = reach(&leaf.bucket);
    let (name, on) = (leaf.path.join(" "), transports.join(","));
    let (intent, note) = (intent_name(leaf), note.unwrap_or("-"));
    format!("{name:<26} {intent:<6} {on:<13} {status:<9} {note}")
}

/// The whole list, sorted by command, as text or JSON.
fn render(format: PrintFormat) -> String {
    let mut leaves: Vec<&Leaf> = partition().iter().collect();
    leaves.sort_by_key(|l| l.path);
    match format {
        PrintFormat::Text => leaves.iter().map(|l| line(l) + "\n").collect(),
        PrintFormat::Json => {
            let rows: Vec<Value> = leaves.iter().map(|l| row(l)).collect();
            let version = env!("CARGO_PKG_VERSION");
            format!("{:#}\n", json!({ "version": version, "commands": rows }))
        }
    }
}

pub(crate) fn cmd_surface(args: &SurfaceArgs) -> Result<(), ForjarError> {
    print!("{}", render(args.format));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_formats_list_every_command_once_and_sorted() {
        let doc: Value = serde_json::from_str(&render(PrintFormat::Json)).unwrap();
        let rows = doc["commands"].as_array().unwrap();
        assert_eq!(rows.len(), partition().len());
        let text = render(PrintFormat::Text);
        assert_eq!(text.lines().count(), rows.len());
        for (row, line) in rows.iter().zip(text.lines()) {
            assert!(line.starts_with(row["command"].as_str().unwrap()), "{line}");
        }
        let names: Vec<_> = rows.iter().map(|r| r["command"].as_str()).collect();
        assert!(names.contains(&Some("gate comply")), "a nested command");
        assert!(names.contains(&Some("surface")), "it lists itself");
    }

    #[test]
    fn only_a_leading_host_is_the_default_noun() {
        for (typed, meant) in [
            ("forjar host apply --yes", "forjar apply --yes"),
            ("forjar -v host apply", "forjar -v apply"),
            ("forjar host", "forjar"),
            ("forjar exec host -- ls", "forjar exec host -- ls"),
            ("forjar host host", "forjar host"),
            ("forjar gate comply", "forjar gate comply"),
            ("forjar", "forjar"),
        ] {
            let got = without_default_noun(typed.split(' ').map(OsString::from));
            assert_eq!(
                got,
                meant.split(' ').map(OsString::from).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_command_off_the_shared_surface_says_why() {
        let doc: Value = serde_json::from_str(&render(PrintFormat::Json)).unwrap();
        for row in doc["commands"].as_array().unwrap() {
            let shared = row["transports"].as_array().unwrap().len() == 3;
            assert_eq!(shared, row["status"] == "unified", "{row}");
            assert_eq!(shared, row["note"].is_null(), "{row}");
        }
    }
}
