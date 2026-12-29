//! The saved list of `forjar find-index`: one SQLite file, built aside and renamed into place.

use crate::core::error::{ErrorClass, ForjarError};
use crate::core::find_query::kind_name;
use crate::core::find_walker::{gone, walk_all, EntryKind, WalkEntry};
use rusqlite::{params, Connection, OpenFlags, Row};
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read};
use std::ops::ControlFlow;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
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

/// A saved list, open for reading. A rebuild does not change what an open list holds.
pub struct List {
    conn: Connection,
    file: PathBuf,
    root: PathBuf,
    mark: String,
    started: i64,
    not_read: Vec<PathBuf>,
}

impl List {
    /// Opens a list of this layout that holds as many entries as it was saved with. A file that was
    /// cut short is refused; bytes changed inside a whole file are not noticed.
    pub fn open(file: &Path) -> Result<List, ForjarError> {
        // A pipe would block the open, so only a regular file is looked at.
        let meta = std::fs::metadata(file).map_err(|e| fail(file, e))?;
        if !meta.is_file() || !is_index(file).map_err(|e| fail(file, e))? {
            return Err(fail(file, "is not a find index"));
        }
        if !is_whole(file).map_err(|e| fail(file, e))? {
            return Err(fail(file, "is damaged: it has not its saved length"));
        }
        // SQLite would mix what another program left here into the list. A build leaves neither.
        let real = std::fs::canonicalize(file).map_err(|e| fail(file, e))?;
        for left in ["-wal", "-journal"].map(|ext| sibling(&real, ext)) {
            if left.symlink_metadata().is_ok() {
                return Err(fail(&left, "was left by another program"));
            }
        }
        let db = |e: rusqlite::Error| fail(file, e);
        let conn = open(file, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(db)?;
        let layout: i32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(db)?;
        if layout != LAYOUT {
            return Err(stale(file, "is of another layout; build it again"));
        }
        let sql = "SELECT root, mark, started, entries, (SELECT count(*) FROM entry) FROM snapshot";
        let (root, mark, started, saved, held) = conn
            .query_row(sql, [], |r| {
                let root: Vec<u8> = r.get(0)?;
                let counts: (i64, i64) = (r.get(3)?, r.get(4)?);
                Ok((root, r.get(1)?, r.get(2)?, counts.0, counts.1))
            })
            .map_err(db)?;
        if held != saved {
            let why = format!("is damaged: it holds {held} of {saved} entries");
            return Err(fail(file, why));
        }
        let sql = "SELECT path FROM lost ORDER BY rowid";
        let not_read = conn.prepare(sql).and_then(|mut all| {
            let names = all.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
            names
                .map(|n| n.map(|n| PathBuf::from(OsString::from_vec(n))))
                .collect::<rusqlite::Result<Vec<_>>>()
        });
        let not_read = not_read.map_err(db)?;
        let sql = "SELECT not_read FROM snapshot";
        let counted: i64 = conn.query_row(sql, [], |r| r.get(0)).map_err(db)?;
        if counted != not_read.len() as i64 {
            return Err(fail(file, "is damaged: it lost names of what was not read"));
        }
        Ok(List {
            root: PathBuf::from(OsString::from_vec(root)),
            file: file.to_path_buf(),
            conn,
            mark,
            started,
            not_read,
        })
    }

    /// What the scan could not read. A list with any path here is incomplete.
    pub fn not_read(&self) -> &[PathBuf] {
        &self.not_read
    }

    /// The age of the list in seconds. An error when it is not the list of the folder that is at
    /// `root` now, or is older than `max_age` seconds.
    pub fn age(&self, root: &Path, max_age: Option<u64>) -> Result<u64, ForjarError> {
        if self.root != root || self.mark != mark(root)? {
            let why = format!(
                "is not a list of {} as it is now: it was built for {}",
                root.display(),
                self.root.display()
            );
            return Err(stale(&self.file, why));
        }
        // A start time after now, or one that fits no clock, gives no age to trust.
        let age = now().checked_sub(self.started);
        let age = age.and_then(|a| u64::try_from(a).ok());
        let age =
            age.ok_or_else(|| stale(&self.file, "is dated after the clock of this machine"))?;
        match max_age {
            Some(max) if age > max => {
                let why = format!("is {age} s old, more than {max} s");
                Err(stale(&self.file, why))
            }
            _ => Ok(age),
        }
    }

    /// Hands each entry to `on_entry` in the order of the scan. A `Break` stops.
    pub fn each(
        &self,
        on_entry: &mut dyn FnMut(WalkEntry) -> ControlFlow<()>,
    ) -> Result<(), ForjarError> {
        let db = |e: rusqlite::Error| fail(&self.file, e);
        let mut all = self
            .conn
            .prepare("SELECT * FROM entry ORDER BY rowid")
            .map_err(db)?;
        let mut rows = all.query([]).map_err(db)?;
        while let Some(row) = rows.next().map_err(db)? {
            if on_entry(entry(row).map_err(db)?).is_break() {
                break;
            }
        }
        Ok(())
    }
}

/// The entry that `put` stored as `row`.
fn entry(row: &Row) -> rusqlite::Result<WalkEntry> {
    use EntryKind::{Dir, File, OpaqueStore, Other, Symlink};
    let path = PathBuf::from(OsString::from_vec(row.get(0)?));
    let word: String = row.get(1)?;
    let kind = [File, Dir, Symlink, OpaqueStore, Other]
        .into_iter()
        .find(|k| kind_name(*k) == word)
        .ok_or(rusqlite::Error::InvalidQuery)?;
    let number = |i| row.get::<_, i64>(i).map(|n| n as u64);
    Ok(WalkEntry {
        parent: path.parent().unwrap_or(&path).to_path_buf(),
        path,
        kind,
        allocated_bytes: number(2)?,
        logical_bytes: number(3)?,
        mtime: row.get(4)?,
        uid: row.get(5)?,
        nlink: number(6)?,
        dev: number(7)?,
        ino: number(8)?,
    })
}

/// A list that may not be used: exit 5, so that a caller can tell it from every other failure.
fn stale(file: &Path, why: impl std::fmt::Display) -> ForjarError {
    let text = format!("find: {} {why}", file.display());
    ForjarError::new(ErrorClass::StaleList, text)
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

/// True when the file is as long as its header says. SQLite reads bytes cut off the last page as
/// zeros. One handle for both: a rebuild may rename another file into place meanwhile.
fn is_whole(path: &Path) -> std::io::Result<bool> {
    let mut head = [0; 32];
    let mut file = File::open(path)?;
    file.read_exact(&mut head)?;
    let size = u16::from_be_bytes([head[16], head[17]]);
    let page = if size == 1 { 65_536 } else { u64::from(size) };
    let pages = u32::from_be_bytes([head[28], head[29], head[30], head[31]]);
    Ok(file.metadata()?.len() == page * u64::from(pages))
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

#[cfg(test)]
#[path = "find_store_read_tests.rs"]
mod read_tests;
