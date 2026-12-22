//! `forjar find`: a live scan of one filesystem for file names that contain every given word.

use super::commands::FindArgs;
use crate::core::find_exclude::is_excluded_secret_path;
use crate::core::find_walker::{
    decode_mount_path, parse_bind_mirrors, walk_root, EntryKind, WalkEntry,
};
use std::collections::HashSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

pub(crate) fn cmd_find(args: &FindArgs) -> Result<(), String> {
    let words = parse_words(&args.words)?;
    let shown = args.root.display();
    let root = std::fs::canonicalize(&args.root)
        .map_err(|e| format!("find: cannot read root {shown}: {e}"))?;
    let (mount, table) =
        mount_table(&root).map_err(|e| format!("find: cannot read the mounts at {shown}: {e}"))?;
    let names = Names::of(&root, &mount, &table)
        .ok_or_else(|| format!("find: the mount that holds {shown} is not in the mount table"))?;
    if is_excluded_secret_path(&args.root) || names.is_secret(&root) {
        return Err(format!("find: {shown} is excluded: it is a secret path"));
    }
    let entries = walk_root(&root, &mirrors_below(&root, &table)).map_err(|e| e.to_string())?;
    print_matches(&mut std::io::stdout().lock(), &entries, &words, &names)
}

/// Prints each entry whose name has every word, unless one of its names is secret.
fn print_matches(
    out: &mut impl Write,
    entries: &[WalkEntry],
    words: &[String],
    names: &Names,
) -> Result<(), String> {
    let listed = |e: &&WalkEntry| name_has_all(&e.path, words) && !names.is_secret(&e.path);
    for e in entries.iter().filter(listed) {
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

/// The id of the mount that shows `root`, and the mount table. The kernel is asked for the id,
/// because the table also lists mounts that a later mount has covered.
#[cfg(target_os = "linux")]
fn mount_table(root: &Path) -> std::io::Result<(String, String)> {
    use std::os::fd::AsRawFd;
    // The `.` makes a root that is not a folder an error instead of opening it.
    let dir = std::fs::File::open(root.join("."))?;
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", dir.as_raw_fd()))?;
    let id = info.lines().find_map(|l| l.strip_prefix("mnt_id:"));
    let table = std::fs::read_to_string("/proc/self/mountinfo")?;
    Ok((id.unwrap_or_default().trim().to_string(), table))
}

/// Elsewhere there are no bind mounts: one made-up mount at `/`.
#[cfg(not(target_os = "linux"))]
fn mount_table(_root: &Path) -> std::io::Result<(String, String)> {
    Ok(("1".into(), "1 0 0:0 / / rw".into()))
}

/// Every name the mount table gives to the scanned folder and to what is below it.
struct Names {
    root: PathBuf,
    /// Where `root` sits inside the filesystem that is mounted there.
    source: PathBuf,
    /// All mounts of that filesystem: the folder inside it, and where that folder is shown.
    mounts: Vec<(PathBuf, PathBuf)>,
}

impl Names {
    fn of(root: &Path, mount: &str, table: &str) -> Option<Self> {
        let rows: Vec<_> = table
            .lines()
            .filter_map(|line| {
                let mut f = line.split(' ');
                let (id, _parent, device) = (f.next()?, f.next()?, f.next()?);
                let folder = (decode_mount_path(f.next()?), decode_mount_path(f.next()?));
                Some((id, device, folder))
            })
            .collect();
        let (_, device, (inside, at)) = rows.iter().find(|row| row.0 == mount)?;
        Some(Self {
            root: root.to_path_buf(),
            source: inside.join(root.strip_prefix(at).ok()?),
            mounts: rows
                .iter()
                .filter(|row| row.1 == *device)
                .map(|row| row.2.clone())
                .collect(),
        })
    }

    /// True when any name of `path`, which is at or below the root, is a secret path.
    fn is_secret(&self, path: &Path) -> bool {
        let inner = self
            .source
            .join(path.strip_prefix(&self.root).unwrap_or(path));
        let shown_as_secret = |(inside, at): &(PathBuf, PathBuf)| {
            inner
                .strip_prefix(inside)
                .is_ok_and(|below| is_excluded_secret_path(&at.join(below)))
        };
        is_excluded_secret_path(path)
            || is_excluded_secret_path(&inner)
            || self.mounts.iter().any(shown_as_secret)
    }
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
