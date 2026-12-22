//! `forjar find`: a live scan of one filesystem for file names that contain every given word.

use super::commands::FindArgs;
use crate::core::find_exclude::is_excluded_secret_path;
use crate::core::find_walker::{decode_mount_path, parse_bind_mirrors, walk_root, EntryKind};
use std::collections::HashSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

pub(crate) fn cmd_find(args: &FindArgs) -> Result<(), String> {
    let words = parse_words(&args.words)?;
    let shown = args.root.display();
    let root = std::fs::canonicalize(&args.root)
        .map_err(|e| format!("find: cannot read root {shown}: {e}"))?;
    let table = mountinfo()?;
    let source = source_of(&root, &table);
    if is_excluded_secret_path(&args.root) || is_secret(&root, &root, &source) {
        return Err(format!("find: {shown} is excluded: it is a secret path"));
    }
    let entries = walk_root(&root, &mirrors_below(&root, &table)).map_err(|e| e.to_string())?;
    let mut out = std::io::stdout().lock();
    for e in entries.iter().filter(|e| name_has_all(&e.path, &words)) {
        if is_secret(&e.path, &root, &source) {
            continue;
        }
        match writeln!(out, "{:<7} {}", kind_name(e.kind), one_line(&e.path)) {
            Ok(()) => {}
            // A reader that stopped early (`| head`) is a normal end, not an error.
            Err(e) if e.kind() == ErrorKind::BrokenPipe => return Ok(()),
            Err(e) => return Err(format!("find: write stdout: {e}")),
        }
    }
    Ok(())
}

/// Splits the arguments at white space into lower-case words.
fn parse_words(args: &[String]) -> Result<Vec<String>, String> {
    // An unset shell variable must not widen the search.
    if args.iter().any(|a| a.trim().is_empty()) {
        return Err("find: a word is empty".into());
    }
    let words = || args.iter().flat_map(|a| a.split_whitespace());
    // Reserved for terms such as `size>1G`, so that one is never taken for a file name.
    match words().find(|w| w.contains([':', '<', '>'])) {
        Some(w) => Err(format!(
            "find: `{w}` is not a plain word (`:`, `<` and `>` are reserved)"
        )),
        None => Ok(words().map(str::to_lowercase).collect()),
    }
}

fn name_has_all(path: &Path, words: &[String]) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    words.iter().all(|w| name.contains(w.as_str()))
}

/// The mount table on Linux; empty elsewhere, where bind mirrors do not exist.
fn mountinfo() -> Result<String, String> {
    if !cfg!(target_os = "linux") {
        return Ok(String::new());
    }
    let table = "/proc/self/mountinfo";
    std::fs::read_to_string(table).map_err(|e| format!("find: read {table}: {e}"))
}

/// Where `root` sits inside the filesystem that is mounted there. A bind mount shows a folder
/// under a second name, and only this path still has the first one.
fn source_of(root: &Path, mountinfo: &str) -> PathBuf {
    mountinfo
        .lines()
        .filter_map(|line| {
            let mut fields = line.split(' ').skip(3);
            let (inside, at) = (fields.next()?, decode_mount_path(fields.next()?));
            let below = root.strip_prefix(&at).ok()?;
            Some((
                at.components().count(),
                decode_mount_path(inside).join(below),
            ))
        })
        // The deepest mount point holds the folder; of two at one point, the later is on top.
        .max_by_key(|(depth, _)| *depth)
        .map_or_else(|| root.to_path_buf(), |(_, source)| source)
}

/// True when `path`, at or below `root`, is a secret path under its own name or under the
/// first name of the folder that is mounted there.
fn is_secret(path: &Path, root: &Path, source: &Path) -> bool {
    let below = path.strip_prefix(root).unwrap_or(path);
    is_excluded_secret_path(path) || is_excluded_secret_path(&source.join(below))
}

/// Bind mirrors to skip. The root the user named is scanned even when it is a mirror itself.
fn mirrors_below(root: &Path, mountinfo: &str) -> HashSet<PathBuf> {
    let mut mirrors = parse_bind_mirrors(mountinfo);
    mirrors.remove(root);
    mirrors
}

fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File => "file",
        EntryKind::Dir => "dir",
        EntryKind::Symlink => "symlink",
        EntryKind::OpaqueStore => "store",
        EntryKind::Other => "other",
    }
}

/// Unicode marks that change the direction of the text around them, or end a line.
fn reorders_text(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// The path with control characters and marks that reorder text escaped, so a file name
/// cannot forge a second row.
fn one_line(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .map(|c| match c.is_control() || reorders_text(c) {
            true => c.escape_default().to_string(),
            false => c.to_string(),
        })
        .collect()
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;
