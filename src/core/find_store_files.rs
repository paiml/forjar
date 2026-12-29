//! The files of a list: where it may lie, what may be beside it, and the lock of a build.

use super::*;

/// Refuses files that are not ours. True: a `tmp` of a build that was killed, to be taken over.
pub(super) fn look(file: &Path, tmp: &Path) -> Result<bool, ForjarError> {
    existing(file, "is not a find index", |p, _| is_index(p))?;
    // SQLite deletes these when it opens an empty `tmp`.
    no_strangers(file)?;
    no_strangers(tmp)?;
    let left = existing(tmp, "is not a find index", |p, len| {
        Ok(len == 0 || is_index(p)?)
    })?;
    if left && is_finished(tmp)? {
        let why = "is a finished list, so it is left alone; remove it if nobody needs it";
        return Err(fail(tmp, why));
    }
    Ok(left)
}

/// Refuses a list beside which another program left files that SQLite would mix in or delete.
pub(super) fn no_strangers(file: &Path) -> Result<(), ForjarError> {
    let beside = ["-wal", "-journal", "-shm"].map(|ext| sibling(file, ext));
    match beside.iter().find(|p| p.symlink_metadata().is_ok()) {
        Some(left) => Err(fail(left, "was left by another program")),
        None => Ok(()),
    }
}

/// True when a build wrote this list to its end. A killed one left no snapshot row.
fn is_finished(list: &Path) -> Result<bool, ForjarError> {
    if std::fs::metadata(list).map_err(|e| fail(list, e))?.len() == 0 {
        return Ok(false);
    }
    let rows = open(list, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|c| c.query_row("SELECT count(*) FROM snapshot", [], |r| r.get::<_, i64>(0)));
    match rows {
        Err(e) if e.to_string().contains("no such table") => Ok(false),
        rows => rows.map(|n| n > 0).map_err(|e| fail(list, e)),
    }
}

/// Refuses a folder for `file` that lies in a git work tree, or that a link moves to another
/// file system than the one the path names.
pub(super) fn check_place(file: &Path) -> Result<(), ForjarError> {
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
pub(super) fn existing(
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

/// Creates `path` for this user only; never opens a file that is already there.
pub(super) fn create_new(path: &Path) -> std::io::Result<File> {
    let mut new = OpenOptions::new();
    new.write(true).create_new(true).mode(0o600).open(path)
}

/// A held build lock. Released by hand: a child forked meanwhile shares the open file.
pub(super) struct Lock(pub(super) File);
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Takes the build lock, or fails at once when another build holds it. The lock file stays.
pub(super) fn lock_build(file: &Path) -> Result<Lock, ForjarError> {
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
