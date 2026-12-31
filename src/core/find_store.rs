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
const BUILDING_APP_ID: i32 = 0x464E_4454; // "FNDT" — unfinished staging index
const LAYOUT: i32 = 1; // a build replaces any version

#[cfg(test)]
mod hooks {
    use std::cell::RefCell;
    use std::path::Path;

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(super) enum Point {
        AfterLock,
        BeforeCreateNew,
        AfterSync,
    }

    type Hook = Box<dyn FnMut(Point, &Path, &Path)>;

    thread_local! {
        static ACTIVE: RefCell<Option<Hook>> = RefCell::new(None);
    }

    pub(super) fn fire(point: Point, file: &Path, tmp: &Path) {
        ACTIVE.with(|cell| {
            if let Some(f) = cell.borrow_mut().as_mut() {
                f(point, file, tmp);
            }
        });
    }

    pub(super) fn with_hook<T>(
        hook: impl FnMut(Point, &Path, &Path) + 'static,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                ACTIVE.with(|cell| *cell.borrow_mut() = None);
            }
        }
        ACTIVE.with(|cell| *cell.borrow_mut() = Some(Box::new(hook)));
        let _reset = Reset;
        run()
    }
}
/// Rows keep the order of the walk. Paths are raw bytes: a file name need not be UTF-8.
const SCHEMA: &str = "
CREATE TABLE entry (path BLOB NOT NULL, kind TEXT NOT NULL,
  allocated_bytes INTEGER NOT NULL, logical_bytes INTEGER NOT NULL, mtime INTEGER NOT NULL,
  uid INTEGER NOT NULL, nlink INTEGER NOT NULL, dev INTEGER NOT NULL, ino INTEGER NOT NULL);
CREATE TABLE lost (path BLOB NOT NULL);
CREATE TABLE snapshot (root BLOB NOT NULL, mark TEXT NOT NULL, started INTEGER NOT NULL,
  entries INTEGER NOT NULL, not_read INTEGER NOT NULL);";

/// Lists `root` into `file` without what `skip` names; returns the count. An error keeps `file`.
/// A root that is skipped or is a secret path gives an empty list. Relative `root` paths are
/// resolved to absolute paths before walking and storing.
///
/// Limits of a walk by path: because the list is built without a filesystem snapshot, it cannot
/// see entries created and removed between directory listings, hard links added elsewhere,
/// individual regular-file or symlink moves across directories, or a concurrent rename whose
/// parent directory metadata does not change or changes after the final check. End-of-walk
/// verification detects vanished/replaced directories and unvisited subdirectories moved into a
/// `ctime`-changed directory (`O(dirs)` memory).
pub fn build(root: &Path, file: &Path, skip: &dyn Fn(&Path) -> bool) -> Result<u64, ForjarError> {
    let root = std::path::absolute(root).map_err(|e| fail(root, e))?;
    check_place(file)?;
    let tmp = sibling(file, ".new");
    // Refused before the lock is made and again under it. True: an unfinished FILE.new to take.
    let look = || {
        existing(file, "is not a find index", |p, _| is_index(p))?;
        check_sqlite_siblings(&tmp)?;
        existing(&tmp, "is not an unfinished find index", |p, len| {
            Ok(len == 0 || is_unfinished_index(p)?)
        })
    };
    look()?;
    let _lock = lock_build(file)?;
    #[cfg(test)]
    hooks::fire(hooks::Point::AfterLock, file, &tmp);
    if look()? {
        std::fs::remove_file(&tmp).map_err(|e| fail(&tmp, e))?;
    }
    #[cfg(test)]
    hooks::fire(hooks::Point::BeforeCreateNew, file, &tmp);
    let tmp_file = create_new(&tmp).map_err(|e| fail(&tmp, e))?;
    let tmp_meta = tmp_file.metadata().map_err(|e| fail(&tmp, e))?;
    let staged = Staged {
        path: &tmp,
        file: &tmp_file,
        id: (tmp_meta.dev(), tmp_meta.ino()),
    };
    let built = fill(&staged, &root, skip).and_then(|filled| {
        let entries = filled.entries;
        commit_staged(&staged, &root, file, filled)?;
        Ok(entries)
    });
    if built.is_err() && has_same_id(&tmp, staged.id) {
        let _ = std::fs::remove_file(&tmp);
    }
    built
}

struct Staged<'a> {
    path: &'a Path,
    file: &'a File,
    id: (u64, u64),
}

struct Filled {
    conn: Connection,
    entries: u64,
    lost: Vec<(PathBuf, std::io::Error)>,
}

/// Verifies `file` and `staged` under the lock, promotes `APP_ID` only after all refusal checks
/// pass, syncs `staged`, and renames it into `file`.
fn commit_staged(
    staged: &Staged<'_>,
    root: &Path,
    file: &Path,
    filled: Filled,
) -> Result<(), ForjarError> {
    // Re-check `file` under the lock BEFORE opening it with SQLite: another program may have
    // swapped a foreign DB or symlink onto `file` mid-scan.
    existing(file, "is not a find index", |p, _| is_index(p))?;
    let old = has_entries(file)?;
    if let Some(why) = refusal(&filled.lost, old) {
        return Err(fail(root, why));
    }
    // An unmounted disk leaves an empty folder, which must not replace what was listed.
    if filled.entries == 0 && old {
        let why = "holds nothing, so the list that has entries is kept (is the disk mounted?)";
        return Err(fail(root, why));
    }
    filled
        .conn
        .execute_batch(&format!("PRAGMA application_id = {APP_ID};"))
        .map_err(|e| fail(staged.path, e))?;
    drop(filled.conn);
    sync_staged(file, staged.path, staged.file)?;
    // Re-verify target file after fsync and staged identity immediately before rename.
    existing(file, "is not a find index", |p, _| is_index(p))?;
    if !has_same_id(staged.path, staged.id) {
        return Err(fail(staged.path, "was replaced during the build"));
    }
    std::fs::rename(staged.path, file).map_err(|e| fail(file, e))
}

fn sync_staged(_file: &Path, tmp: &Path, tmp_file: &File) -> Result<(), ForjarError> {
    tmp_file.sync_all().map_err(|e| fail(tmp, e))?;
    #[cfg(test)]
    hooks::fire(hooks::Point::AfterSync, _file, tmp);
    Ok(())
}

fn has_same_id(path: &Path, id: (u64, u64)) -> bool {
    std::fs::symlink_metadata(path)
        .ok()
        .is_some_and(|m| (m.dev(), m.ino()) == id)
}

/// Refuses when another program's SQLite companion files sit next to `tmp`, since opening `tmp`
/// with SQLite would delete or modify them.
fn check_sqlite_siblings(tmp: &Path) -> Result<(), ForjarError> {
    for ext in ["-journal", "-wal", "-shm"] {
        let side = sibling(tmp, ext);
        match std::fs::symlink_metadata(&side) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Ok(_) => return Err(fail(&side, "already exists, so it is left alone")),
            Err(e) => return Err(fail(&side, e)),
        }
    }
    Ok(())
}

/// True when a list with entries is at `file`. Fails closed if `file` exists and is not a
/// regular file, cannot be read, or has no readable `snapshot` row. Caller must verify
/// `existing(file, ...)` first.
fn has_entries(file: &Path) -> Result<bool, ForjarError> {
    let meta = match std::fs::symlink_metadata(file) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(fail(file, e)),
        Ok(m) => m,
    };
    if !meta.file_type().is_file() {
        return Err(fail(file, "is not a find index"));
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let conn = open(file, flags).map_err(|e| fail(file, e))?;
    Ok(conn
        .query_row("SELECT entries FROM snapshot", [], |r| r.get::<_, i64>(0))
        .unwrap_or(1)
        > 0)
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
    is_index_with_id(path, APP_ID)
}

/// True when `path` is an unfinished staging index from an interrupted build.
fn is_unfinished_index(path: &Path) -> std::io::Result<bool> {
    is_index_with_id(path, BUILDING_APP_ID)
}

fn is_index_with_id(path: &Path, expected_id: i32) -> std::io::Result<bool> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.file_type().is_file() {
        return Ok(false);
    }
    let mut head = [0; 72];
    match file.read_exact(&mut head) {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(false),
        read => read.map(|()| {
            head.starts_with(b"SQLite format 3\0") && head[68..] == expected_id.to_be_bytes()
        }),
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
    acquire_lock(&lock)
}

/// Opens `lock` read-write (needed for exclusive locks on NFS) and takes a non-blocking lock.
fn acquire_lock(lock: &Path) -> Result<Lock, ForjarError> {
    let held = OpenOptions::new().read(true).write(true).open(lock);
    let held = held.map_err(|e| fail(lock, e))?;
    match held.try_lock() {
        Ok(()) => Ok(Lock(held)),
        Err(TryLockError::WouldBlock) => Err(fail(lock, "is held by another build")),
        Err(TryLockError::Error(e)) => Err(fail(lock, e)),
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

/// Writes the list to `staged` in one transaction, keeping `BUILDING_APP_ID` until `commit_staged`.
fn fill(
    staged: &Staged<'_>,
    root: &Path,
    skip: &dyn Fn(&Path) -> bool,
) -> Result<Filled, ForjarError> {
    let tmp = staged.path;
    let db = |e: rusqlite::Error| fail(tmp, e);
    if !has_same_id(tmp, staged.id) {
        return Err(fail(tmp, "was replaced during the build"));
    }
    check_sqlite_siblings(tmp)?;
    let mark = mark(root)?;
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let conn = open(tmp, flags).map_err(db)?;
    // No journal: a failed build is thrown away as a whole. Mark as unfinished until COMMIT.
    conn.execute_batch(&format!(
        "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;
         PRAGMA application_id = {BUILDING_APP_ID}; PRAGMA user_version = {LAYOUT}; {SCHEMA} BEGIN;"
    ))
    .map_err(db)?;
    let started = now();
    let (mut entries, mut stored) = (0_u64, Ok(()));
    let mut lost = Vec::new();
    let mut each = |e: WalkEntry| {
        if (e.dev, e.ino) == staged.id {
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
    for (path, _) in &lost {
        conn.execute("INSERT INTO lost VALUES (?1)", [bytes(path)])
            .map_err(db)?;
    }
    let not_read = lost.len() as i64;
    let snapshot = params![bytes(root), mark, started, entries as i64, not_read];
    conn.execute("INSERT INTO snapshot VALUES (?1, ?2, ?3, ?4, ?5)", snapshot)
        .map_err(db)?;
    conn.execute_batch("COMMIT").map_err(db)?;
    Ok(Filled {
        conn,
        entries,
        lost,
    })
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
#[path = "find_store_fault_tests.rs"]
mod fault_tests;

#[cfg(test)]
#[path = "find_store_lost_tests.rs"]
mod lost_tests;
