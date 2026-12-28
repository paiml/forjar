//! `forjar find`: a live scan of one filesystem for files that match every given term.

use super::commands::{FindArgs, FindIndexArgs};
use crate::core::error::ForjarError;
use crate::core::find_exclude::is_excluded_secret_path;
use crate::core::find_query::{kind_name, Query};
use crate::core::find_walker::{decode_mount_path, parse_bind_mirrors, walk_each, WalkEntry};
#[cfg(unix)]
use crate::core::resolver::staleness::parse_duration_secs;
use std::collections::HashSet;
use std::io::{ErrorKind, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

pub(crate) fn cmd_find(args: &FindArgs) -> Result<(), ForjarError> {
    // An unset shell variable must not widen the search.
    if args.terms.iter().any(|t| t.trim().is_empty()) {
        return Err(ForjarError::other("find: a term is empty"));
    }
    let query = Query::parse(&args.terms.join(" "))
        .map_err(|e| ForjarError::other(format!("find: {e}")))?;
    let names = names_at(&args.root)?;
    let out = &mut std::io::stdout().lock();
    match &args.db {
        Some(db) => from_list(out, &names, db, &query, args),
        None => scan(out, &names, &query, args.json),
    }
}

/// The scanned folder and its other names. A root that is a secret path is refused.
fn names_at(given: &Path) -> Result<Names, ForjarError> {
    let shown = given.display();
    let root = std::fs::canonicalize(given)
        .map_err(|e| ForjarError::other(format!("find: cannot read root {shown}: {e}")))?;
    let (mount, table) = mount_table(&root)
        .map_err(|e| ForjarError::other(format!("find: cannot read the mounts at {shown}: {e}")))?;
    let names = Names::of(&root, &mount, &table).ok_or_else(|| {
        ForjarError::other(format!(
            "find: the mount that holds {shown} is not in the mount table"
        ))
    })?;
    if is_excluded_secret_path(given) || names.is_secret(&root) {
        return Err(ForjarError::other(format!(
            "find: {shown} is excluded: it is a secret path"
        )));
    }
    Ok(names)
}

/// `forjar find-index`: saves what one scan sees, so that later searches need no scan.
#[cfg(unix)]
pub(crate) fn cmd_find_index(args: &FindIndexArgs) -> Result<(), ForjarError> {
    let entries = save(&names_at(&args.root)?, &args.db)?;
    // The list is already in place, so a closed stdout does not fail the build.
    let _ = writeln!(std::io::stdout(), "indexed {entries} entries");
    let list = crate::core::find_store::List::open(&args.db)?;
    let lost = list.not_read();
    if !lost.is_empty() {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "incomplete: {} paths could not be read:", lost.len());
        for path in lost.iter().take(20) {
            let _ = writeln!(out, "  {}", one_line(path));
        }
    }
    Ok(())
}

/// Saves the entries of `names.root`, without second copies and secret paths.
#[cfg(unix)]
fn save(names: &Names, db: &Path) -> Result<u64, ForjarError> {
    crate::core::find_store::build(&names.root, db, &|p| names.is_hidden(p))
}

/// A list needs Unix file metadata.
#[cfg(not(unix))]
pub(crate) fn cmd_find_index(_args: &FindIndexArgs) -> Result<(), ForjarError> {
    Err(ForjarError::other(
        "find-index: not supported on this platform",
    ))
}

/// Prints each entry that matches the query as it is found.
fn scan(out: &mut impl Write, names: &Names, query: &Query, json: bool) -> Result<(), ForjarError> {
    let mut written = Ok(());
    walk_each(&names.root, &|p| names.is_hidden(p), &mut |e| {
        print(out, &mut written, query, json, &e)
    })?;
    end(written)
}

/// Writes the entry when it matches. A failed write ends the search.
fn print(
    out: &mut impl Write,
    written: &mut std::io::Result<()>,
    query: &Query,
    json: bool,
    e: &WalkEntry,
) -> ControlFlow<()> {
    if query.matches(e) {
        *written = writeln!(out, "{}", row(e, json));
    }
    match written {
        Ok(()) => ControlFlow::Continue(()),
        Err(_) => ControlFlow::Break(()),
    }
}

fn end(written: std::io::Result<()>) -> Result<(), ForjarError> {
    match written {
        // A reader that stopped early (`| head`) is a normal end, not an error.
        Err(e) if e.kind() != ErrorKind::BrokenPipe => {
            Err(ForjarError::other(format!("find: write stdout: {e}")))
        }
        _ => Ok(()),
    }
}

/// The same search over a saved list. The first line says how old the list is.
#[cfg(unix)]
fn from_list(
    out: &mut impl Write,
    names: &Names,
    db: &Path,
    query: &Query,
    args: &FindArgs,
) -> Result<(), ForjarError> {
    let max_age = args.max_age.as_deref().map(parse_duration_secs).transpose();
    let max_age = max_age.map_err(|e| ForjarError::other(format!("find: --max-age: {e}")))?;
    let list = crate::core::find_store::List::open(db)?;
    let age = list.age(&names.root, max_age)?;
    let lost = list.not_read().len();
    let mut head = serde_json::json!({ "type": "list", "list_age_secs": age });
    let mut text = format!("# from a list {age} s old");
    if lost > 0 {
        head["incomplete"] = true.into();
        head["not_read"] = lost.into();
        text = format!("{text}, incomplete: {lost} paths could not be read");
    }
    let head = if args.json { head.to_string() } else { text };
    let mut written = writeln!(out, "{head}");
    if written.is_ok() {
        let covered = names.covered()?;
        // The walk does not enter a covered folder, so a listed path is asked for each folder above it.
        let is_covered = |path: &Path| {
            let mut above = path.ancestors().take_while(|p| *p != names.root);
            !covered.is_empty() && above.any(|p| covered.contains(p))
        };
        list.each(&mut |e| {
            // The secret and mount rules of today also hold for what was listed before.
            if query.matches(&e) && (names.is_hidden(&e.path) || is_covered(&e.path)) {
                return ControlFlow::Continue(());
            }
            print(out, &mut written, query, args.json, &e)
        })?;
    }
    end(written)
}

#[cfg(not(unix))]
fn from_list(
    _out: &mut impl Write,
    _names: &Names,
    _db: &Path,
    _query: &Query,
    _args: &FindArgs,
) -> Result<(), ForjarError> {
    Err(ForjarError::other(
        "find: --db is not supported on this platform",
    ))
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
    /// Mounts that show a second copy of a folder.
    mirrors: HashSet<PathBuf>,
    /// Where anything is mounted below `root`.
    #[cfg(unix)]
    points: Vec<PathBuf>,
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
            mirrors: mirrors_below(root, table),
            #[cfg(unix)]
            points: rows
                .iter()
                .map(|row| &row.2 .1)
                .filter(|at| at.starts_with(root) && *at != root)
                .cloned()
                .collect(),
        })
    }

    /// The mount points below the root that a live scan does not enter: second copies, and what
    /// is not on the disk of the root. The disk is asked, because the table also names mounts
    /// that a later mount has covered.
    #[cfg(unix)]
    fn covered(&self) -> Result<HashSet<PathBuf>, ForjarError> {
        use std::os::unix::fs::MetadataExt;
        let shown = self.root.display();
        let root = std::fs::metadata(&self.root)
            .map_err(|e| ForjarError::other(format!("find: cannot read root {shown}: {e}")))?;
        let same_disk =
            |at: &Path| std::fs::symlink_metadata(at).is_ok_and(|m| m.dev() == root.dev());
        let left_out = |at: &&PathBuf| self.mirrors.contains(*at) || !same_disk(at);
        Ok(self.points.iter().filter(left_out).cloned().collect())
    }

    /// True for a second copy of a folder, and for a secret path.
    fn is_hidden(&self, path: &Path) -> bool {
        self.mirrors.contains(path) || self.is_secret(path)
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

/// Unicode marks that change the direction of the text around them, or end a line.
fn reorders_text(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// One match as text, or as a JSON object. `path_lossy` says that the path is not valid UTF-8,
/// so the text in `path` does not name the file.
fn row(e: &WalkEntry, json: bool) -> String {
    let kind = kind_name(e.kind);
    if !json {
        return format!("{kind:<7} {}", one_line(&e.path));
    }
    serde_json::json!({
        "path": e.path.to_string_lossy(), "path_lossy": e.path.to_str().is_none(),
        "kind": kind, "mtime": e.mtime, "uid": e.uid,
    })
    .to_string()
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
