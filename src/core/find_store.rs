//! The saved list of `forjar find-index`: one SQLite file, built aside and renamed into place.

use crate::core::error::ForjarError;
use crate::core::find_query::kind_name;
use crate::core::find_walker::{gone, walk_all, WalkEntry};
use rusqlite::{params, Connection, OpenFlags};
use std::fs::{File, OpenOptions, TryLockError};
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
/// `root` must be absolute: the rules for secret paths look at the folders above a file too.
pub fn build(root: &Path, file: &Path, skip: &dyn Fn(&Path) -> bool) -> Result<u64, ForjarError> {
    if !root.is_absolute() {
        return Err(fail(root, "is not an absolute path"));
    }
    check_place(file)?;
    let tmp = sibling(file, ".new");
    // Refused before the lock is made and again under it. True: a FILE.new to take over.
    let look = || {
        existing(file, "is not a find index", |p, _| is_index(p))?;
        existing(&tmp, "is not a find index", |p, len| {
            Ok(len == 0 || is_index(p)?)
        })
    };
    look()?;
    let _lock = lock_build(file)?;
    if look()? {
        std::fs::remove_file(&tmp).map_err(|e| fail(&tmp, e))?;
    }
    let made = create_new(&tmp).map_err(|e| fail(&tmp, e))?;
    let built = fill(&tmp, root, file, skip).and_then(|entries| {
        // An unmounted disk leaves an empty folder, which must not replace what was listed.
        if entries == 0 && has_entries(file)? {
            let why = "holds nothing, so the list that has entries is kept (is the disk mounted?)";
            return Err(fail(root, why));
        }
        made.sync_all().map_err(|e| fail(&tmp, e))?;
        if !is_ours(&made, &tmp) {
            return Err(fail(&tmp, "was replaced meanwhile, so it is left alone"));
        }
        std::fs::rename(&tmp, file).map_err(|e| fail(file, e))?;
        Ok(entries)
    });
    if built.is_err() && is_ours(&made, &tmp) {
        let _ = std::fs::remove_file(&tmp);
    }
    built
}

/// True while `tmp` is the file this build made. The open handle keeps its inode from reuse.
fn is_ours(made: &File, tmp: &Path) -> bool {
    match (made.metadata(), tmp.symlink_metadata()) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    }
}

/// True when a list with entries is at `file`. One of another layout counts as none. One that
/// can not be read is an error, so that it is kept.
fn has_entries(file: &Path) -> Result<bool, ForjarError> {
    if !existing(file, "is not a find index", |p, _| is_index(p))? {
        return Ok(false);
    }
    let count = |c: Connection| {
        let layout: i32 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if layout != LAYOUT {
            return Ok(0);
        }
        c.query_row("SELECT entries FROM snapshot", [], |r| r.get::<_, i64>(0))
    };
    open(file, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(count)
        .map(|n| n > 0)
        .map_err(|e| fail(file, format!("can not be read, so it is kept: {e}")))
}

/// Refuses a folder for `file` that lies in a git work tree, or that a link moves to another
/// file system than the one the path names.
fn check_place(file: &Path) -> Result<(), ForjarError> {
    let named = std::path::absolute(file).map_err(|e| fail(file, e))?;
    let folder = named.parent().unwrap_or(&named);
    let real = std::fs::canonicalize(folder).map_err(|e| fail(folder, e))?;
    if real
        .ancestors()
        .any(|a| a.join(".git").symlink_metadata().is_ok())
    {
        return Err(fail(file, "lies in a git work tree"));
    }
    for step in folder.ancestors() {
        let link = step.symlink_metadata().map_err(|e| fail(step, e))?;
        if link.is_symlink()
            && std::fs::metadata(step).map_err(|e| fail(step, e))?.dev() != link.dev()
        {
            return Err(fail(step, "is a link to another file system"));
        }
    }
    Ok(())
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

/// A held build lock. Released by hand: a child forked meanwhile shares the open file.
struct Lock(File);
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Takes the build lock, or fails at once when another build holds it. The lock file stays.
fn lock_build(file: &Path) -> Result<Lock, ForjarError> {
    let lock = sibling(file, ".lock");
    match create_new(&lock) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(fail(&lock, e)),
        _ => existing(&lock, "is not a lock file", |_, len| Ok(len == 0))?,
    };
    // Open for writing too: an exclusive lock on NFS needs that.
    let held = OpenOptions::new().read(true).write(true).open(&lock);
    let held = held.map_err(|e| fail(&lock, e))?;
    match held.try_lock() {
        Ok(()) => Ok(Lock(held)),
        Err(TryLockError::WouldBlock) => Err(fail(&lock, "is held by another build")),
        Err(TryLockError::Error(e)) => Err(fail(&lock, e)),
    }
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

/// Why a scan that could not read `lost` may not be put in place; `old`: a list with entries is
/// there. A folder that may not be read, or has too long a path, stays so: it is named instead.
fn refusal(lost: &[(PathBuf, std::io::Error)], old: bool) -> Option<String> {
    lost.iter().find_map(|(path, e)| match e.kind() {
        ErrorKind::PermissionDenied | ErrorKind::InvalidFilename => None,
        _ if gone(e) && !old => None,
        _ if gone(e) => Some(format!(
            "was not scanned in full: {} went away, so the list that has entries is kept",
            path.display()
        )),
        _ => Some(format!(
            "was not scanned: {}: {e}, so no list is written",
            path.display()
        )),
    })
}

/// Writes the list for `file` to `tmp` in one transaction, without `tmp` itself.
fn fill(
    tmp: &Path,
    root: &Path,
    file: &Path,
    skip: &dyn Fn(&Path) -> bool,
) -> Result<u64, ForjarError> {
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
    // Asked only when it matters: a list that can not be read may be replaced by a full scan.
    let old = lost.iter().any(|(_, e)| gone(e)) && has_entries(file)?;
    if let Some(why) = refusal(&lost, old) {
        return Err(fail(root, why));
    }
    for (path, _) in &lost {
        conn.execute("INSERT INTO lost VALUES (?1)", [bytes(path)])
            .map_err(db)?;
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

#[cfg(test)]
#[path = "find_store_lost_tests.rs"]
mod lost_tests;
