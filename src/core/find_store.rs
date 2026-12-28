//! The saved list of `forjar find-index`: one SQLite file, built aside and renamed into place.

use crate::core::error::ForjarError;
use crate::core::find_query::kind_name;
use crate::core::find_walker::{walk_all, WalkEntry};
use rusqlite::{params, Connection, OpenFlags};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::ops::ControlFlow;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const APP_ID: i32 = 0x4649_4E44; // "FIND"
const LAYOUT: i32 = 1; // a build replaces any version
/// Rows keep the order of the walk. Paths are raw bytes: a file name need not be UTF-8.
const SCHEMA: &str = "
CREATE TABLE entry (path BLOB NOT NULL, kind TEXT NOT NULL,
  allocated_bytes INTEGER NOT NULL, logical_bytes INTEGER NOT NULL, mtime INTEGER NOT NULL,
  uid INTEGER NOT NULL, nlink INTEGER NOT NULL, dev INTEGER NOT NULL, ino INTEGER NOT NULL);
CREATE TABLE lost (path BLOB NOT NULL);
CREATE TABLE snapshot (root BLOB NOT NULL, mark TEXT NOT NULL, started INTEGER NOT NULL,
  entries INTEGER NOT NULL, not_read INTEGER NOT NULL);";

/// Lists `root` into `file` without what `skip` names; returns the count. An error keeps `file`.
/// A root that is skipped or is a secret path gives an empty list.
pub fn build(root: &Path, file: &Path, skip: &dyn Fn(&Path) -> bool) -> Result<u64, ForjarError> {
    let tmp = sibling(file, ".new");
    // True: a FILE.new to take over.
    let look = || {
        existing(file, "is not a find index", |p, _| is_index(p))?;
        existing(&tmp, "is not a find index", |p, len| {
            Ok(len == 0 || is_index(p)?)
        })
    };
    if look()? {
        std::fs::remove_file(&tmp).map_err(|e| fail(&tmp, e))?;
    }
    create_new(&tmp).map_err(|e| fail(&tmp, e))?;
    let built = fill(&tmp, root, skip).and_then(|entries| {
        let synced = File::open(&tmp).and_then(|f| f.sync_all());
        synced.map_err(|e| fail(&tmp, e))?;
        std::fs::rename(&tmp, file).map_err(|e| fail(file, e))?;
        Ok(entries)
    });
    if built.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    built
}

/// True: a regular file that `keep` accepts. False: nothing there. Anything else is an error.
fn existing(
    path: &Path,
    why: &str,
    keep: impl Fn(&Path, u64) -> std::io::Result<bool>,
) -> Result<bool, ForjarError> {
    let meta = match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        found => found.map_err(|e| fail(path, e))?,
    };
    match meta.is_file() && keep(path, meta.len()).map_err(|e| fail(path, e))? {
        true => Ok(true),
        false => Err(fail(path, format!("{why}, so it is left alone"))),
    }
}

/// Reads the header bytes: opening a database of another program could add files next to it.
fn is_index(path: &Path) -> std::io::Result<bool> {
    let mut head = [0; 72];
    match File::open(path)?.read_exact(&mut head) {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(false),
        read => read
            .map(|()| head.starts_with(b"SQLite format 3\0") && head[68..] == APP_ID.to_be_bytes()),
    }
}

/// Opens a database by its absolute path: SQLite reads a name `file:...` as a URI.
fn open(path: &Path, flags: OpenFlags) -> rusqlite::Result<Connection> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    Connection::open_with_flags(path, flags)
}

/// Creates `path` for this user only; never opens a file that is already there.
fn create_new(path: &Path) -> std::io::Result<File> {
    let mut new = OpenOptions::new();
    new.write(true).create_new(true).mode(0o600).open(path)
}

/// Tells the folder `root` from one on another disk that was given the same device number, when
/// the file system has an id or a birth time of its own. FAT and squashfs have neither, and a
/// musl build reads no birth time.
fn mark(root: &Path) -> Result<String, ForjarError> {
    let at = |e: std::io::Error| fail(root, e);
    let meta = std::fs::metadata(root).map_err(at)?;
    let fs = nix::sys::statvfs::statvfs(root).map_err(|e| at(e.into()))?;
    let born = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    let born = born.map_or(0, |d| d.as_nanos());
    let (dev, fsid, ino) = (meta.dev(), fs.filesystem_id(), meta.ino());
    Ok(format!("{dev}:{fsid}:{ino}:{born}"))
}

/// Writes the list to `tmp` in one transaction, without `tmp` itself.
fn fill(tmp: &Path, root: &Path, skip: &dyn Fn(&Path) -> bool) -> Result<u64, ForjarError> {
    let db = |e: rusqlite::Error| fail(tmp, e);
    let own = std::fs::metadata(tmp).map_err(|e| fail(tmp, e))?;
    let mark = mark(root)?;
    let conn = open(tmp, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(db)?;
    // No journal: a failed build is thrown away as a whole.
    conn.execute_batch(&format!(
        "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; PRAGMA application_id = {APP_ID};
         PRAGMA user_version = {LAYOUT}; {SCHEMA} BEGIN;"
    ))
    .map_err(db)?;
    let started = now();
    let (mut entries, mut stored) = (0_u64, Ok(()));
    let mut lost = Vec::new();
    let mut each = |e: WalkEntry| {
        if (e.dev, e.ino) == (own.dev(), own.ino()) {
            return ControlFlow::Continue(());
        }
        stored = put(&conn, &e);
        if stored.is_err() {
            return ControlFlow::Break(());
        }
        entries += 1;
        ControlFlow::Continue(())
    };
    walk_all(root, skip, &mut each, &mut |p, e| {
        lost.push((p.to_path_buf(), e))
    })?;
    stored.map_err(db)?;
    if let Some((path, e)) = lost.first() {
        return Err(fail(path, e));
    }
    let not_read = lost.len() as i64;
    let snapshot = params![bytes(root), mark, started, entries as i64, not_read];
    conn.execute("INSERT INTO snapshot VALUES (?1, ?2, ?3, ?4, ?5)", snapshot)
        .map_err(db)?;
    conn.execute_batch("COMMIT").map_err(db)?;
    Ok(entries)
}

/// Stores one entry. Counters are kept as the same 64 bits, since SQLite integers are signed.
fn put(conn: &Connection, e: &WalkEntry) -> rusqlite::Result<()> {
    let row = params![
        bytes(&e.path),
        kind_name(e.kind),
        e.allocated_bytes as i64,
        e.logical_bytes as i64,
        e.mtime,
        e.uid,
        e.nlink as i64,
        e.dev as i64,
        e.ino as i64
    ];
    let sql = "INSERT INTO entry VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";
    conn.prepare_cached(sql)?.execute(row).map(drop)
}

fn bytes(p: &Path) -> &[u8] {
    p.as_os_str().as_bytes()
}

fn sibling(file: &Path, ext: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(ext);
    PathBuf::from(name)
}

fn now() -> i64 {
    UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64)
}

fn fail(path: &Path, why: impl std::fmt::Display) -> ForjarError {
    ForjarError::other(format!("find list: {} {why}", path.display()))
}

#[cfg(test)]
#[path = "find_store_tests.rs"]
mod tests;
