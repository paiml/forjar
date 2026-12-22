//! `forjar find`: a live scan of one filesystem for files that match a query.

use super::commands::FindArgs;
use crate::core::find_exclude::is_excluded_secret_path;
use crate::core::find_query::{kind_name, Query};
use crate::core::find_walker::{parse_bind_mirrors, walk_root, WalkEntry};
use std::collections::HashSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

pub(crate) fn cmd_find(args: &FindArgs) -> Result<(), String> {
    // An unset shell variable must not widen the search.
    if args.terms.iter().any(|t| t.trim().is_empty()) {
        return Err("find: a term is empty".into());
    }
    let query = Query::parse(&args.terms.join(" "))?;
    let shown = args.root.display();
    let root = std::fs::canonicalize(&args.root)
        .map_err(|e| format!("find: cannot read root {shown}: {e}"))?;
    if is_excluded_secret_path(&args.root) || is_excluded_secret_path(&root) {
        return Err(format!("find: {shown} is excluded: it is a secret path"));
    }
    let mirrors = mirrors_below(&root, &mountinfo()?);
    let mut out = std::io::stdout().lock();
    let entries = walk_root(&root, &mirrors).map_err(|e| e.to_string())?;
    for e in entries.iter().filter(|e| query.matches(e)) {
        match write_row(&mut out, e, args.json) {
            Ok(()) => {}
            // A reader that stopped early (`| head`) is a normal end, not an error.
            Err(e) if e.kind() == ErrorKind::BrokenPipe => return Ok(()),
            Err(e) => return Err(format!("find: write stdout: {e}")),
        }
    }
    Ok(())
}

/// The mount table on Linux; empty elsewhere, where bind mirrors do not exist.
fn mountinfo() -> Result<String, String> {
    if !cfg!(target_os = "linux") {
        return Ok(String::new());
    }
    let table = "/proc/self/mountinfo";
    std::fs::read_to_string(table).map_err(|e| format!("find: read {table}: {e}"))
}

/// Bind mirrors to skip. The root the user named is scanned even when it is a mirror itself.
fn mirrors_below(root: &Path, mountinfo: &str) -> HashSet<PathBuf> {
    let mut mirrors = parse_bind_mirrors(mountinfo);
    mirrors.remove(root);
    mirrors
}

/// Unicode marks that change the direction of the text around them, or end a line.
fn reorders_text(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Writes one match. Control characters and marks that reorder text are escaped in text
/// output, so a file name cannot forge a second row or disguise itself; `path_lossy` marks a
/// JSON path that is not valid UTF-8.
fn write_row(out: &mut impl Write, e: &WalkEntry, json: bool) -> std::io::Result<()> {
    let (path, kind) = (e.path.to_string_lossy(), kind_name(e.kind));
    if json {
        let lossy = e.path.to_str().is_none();
        let row = serde_json::json!({
            "path": path, "path_lossy": lossy, "kind": kind, "mtime": e.mtime, "uid": e.uid,
        });
        return writeln!(out, "{row}");
    }
    let safe: String = path
        .chars()
        .map(|c| match c.is_control() || reorders_text(c) {
            true => c.escape_default().to_string(),
            false => c.to_string(),
        })
        .collect();
    writeln!(out, "{kind:<7} {safe}")
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;
