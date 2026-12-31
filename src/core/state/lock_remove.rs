//! #920: the one way a lock file is removed.
//!
//! Looking at a lock and then removing it are two steps. In between, another
//! forjar can clear it and take a new one, and the removal would hit that one.
//! So whoever removes a lock holds the kernel's lock on that very file, and
//! checks that the path still leads to it. As long as it does, nobody else can
//! take the file away, and no new one can appear under its name. A crash lets
//! the kernel's lock go.

use super::lock_info::{Holder, LockInfo};
use crate::core::error::ForjarError;
use std::fs::File;
use std::io::{ErrorKind, Result};
use std::path::Path;

/// Removes the lock at `path` if it is there and `is_it` accepts its content.
/// `false`: there is no such lock (any more), and nothing was removed.
pub(super) fn remove_if(path: &Path, is_it: impl FnOnce(&str) -> bool) -> Result<bool> {
    remove_if_with_hooks(path, is_it, false, || {}, || {})
}

/// [`remove_if`] with `on_confirmed` run right before the removal.
#[cfg(test)]
pub(super) fn remove_if_observed(
    path: &Path,
    is_it: impl FnOnce(&str) -> bool,
    on_confirmed: impl FnOnce(),
) -> Result<bool> {
    remove_if_with_hooks(path, is_it, false, || {}, on_confirmed)
}

/// Like [`remove_if`], falling back to a plain check-and-remove ONLY when
/// `file.lock()` fails because the filesystem does not support kernel locks.
/// All other errors (including real removal errors from the fallback) propagate.
pub(super) fn remove_if_or_plain(path: &Path, is_it: impl FnOnce(&str) -> bool) -> Result<bool> {
    remove_if_with_hooks(path, is_it, true, || {}, || {})
}

/// [`remove_if`] with `on_opened` run right after opening `path` (before locking).
#[cfg(test)]
pub(super) fn remove_if_after_open(
    path: &Path,
    is_it: impl FnOnce(&str) -> bool,
    on_opened: impl FnOnce(),
) -> Result<bool> {
    remove_if_with_hooks(path, is_it, false, on_opened, || {})
}

fn remove_if_with_hooks(
    path: &Path,
    is_it: impl FnOnce(&str) -> bool,
    fallback: bool,
    on_opened: impl FnOnce(),
    on_confirmed: impl FnOnce(),
) -> Result<bool> {
    let Some(file) = if_there(open(path))? else {
        return Ok(false);
    };
    on_opened();
    if !lock_file(&file, fallback)? {
        return remove_plain_if(path, is_it);
    }
    if !leads_to(path, &file)? || !is_it(&std::io::read_to_string(&file)?) {
        return Ok(false);
    }
    on_confirmed();
    Ok(if_there(std::fs::remove_file(path))?.is_some())
}

/// Returns `Ok(true)` if the kernel lock was acquired, `Ok(false)` if locking
/// is unsupported on this filesystem and `fallback` is enabled, or `Err`.
fn lock_file(file: &File, fallback: bool) -> Result<bool> {
    match file.lock() {
        Ok(()) => Ok(true),
        Err(err) if fallback && is_lock_unsupported(&err) => Ok(false),
        Err(err) => Err(err),
    }
}

pub(super) fn is_lock_unsupported(err: &std::io::Error) -> bool {
    if err.kind() == ErrorKind::Unsupported {
        return true;
    }
    #[cfg(unix)]
    {
        use nix::errno::Errno;
        err.raw_os_error().is_some_and(|code| {
            matches!(
                Errno::from_raw(code),
                Errno::EOPNOTSUPP | Errno::ENOSYS | Errno::ENOLCK
            )
        })
    }
    #[cfg(not(unix))]
    {
        false
    }
}

pub(super) fn remove_plain_if(path: &Path, is_it: impl FnOnce(&str) -> bool) -> Result<bool> {
    let Some(current) = if_there(std::fs::read_to_string(path))? else {
        return Ok(false);
    };
    if !is_it(&current) {
        return Ok(false);
    }
    Ok(if_there(std::fs::remove_file(path))?.is_some())
}

/// `None` where there is no such file.
fn if_there<T>(done: Result<T>) -> Result<Option<T>> {
    match done {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        other => other.map(Some),
    }
}

/// Writable where it can be: NFS gives an exclusive lock only on such a file.
fn open(path: &Path) -> Result<File> {
    let writable = File::options().read(true).write(true).open(path);
    writable.or_else(|_| File::open(path))
}

/// Is the file at `path` still the one that is open? The open file keeps its
/// inode from being used again.
#[cfg(unix)]
fn leads_to(path: &Path, file: &File) -> Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let open = file.metadata()?;
    match std::fs::symlink_metadata(path) {
        Ok(now) => Ok((now.dev(), now.ino()) == (open.dev(), open.ino())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(std::io::Error::new(
            e.kind(),
            format!("{}: {e}", path.display()),
        )),
    }
}

/// Elsewhere an open file can not be replaced under its name.
#[cfg(not(unix))]
fn leads_to(path: &Path, _file: &File) -> Result<bool> {
    path.try_exists()
}

fn validate_force_unlock(
    lock_path: &Path,
    info: &LockInfo,
    expected_id: Option<&str>,
) -> std::result::Result<(), ForjarError> {
    if let Some(id) = expected_id.filter(|id| info.id != *id) {
        return Err(ForjarError::other(format!(
            "refusing --force-unlock {id}: {} now holds a different lock ({})",
            lock_path.display(),
            info.describe()
        )));
    }
    if info.holder() == Holder::LiveLocal {
        return Err(ForjarError::other(format!(
            "refusing to force-unlock {}: its holder is alive on this host ({}); \
             wait for it, or stop that process",
            lock_path.display(),
            info.describe()
        )));
    }
    Ok(())
}

pub(super) fn force_unlock_inner(
    lock_path: &Path,
    expected_id: Option<&str>,
    on_validated: impl FnOnce(),
) -> std::result::Result<(), ForjarError> {
    let Ok(content) = std::fs::read_to_string(lock_path) else {
        return Ok(());
    };
    let info = LockInfo::parse(&content);
    validate_force_unlock(lock_path, &info, expected_id)?;
    on_validated();
    // Exactly the lock judged above: one that replaced it stays (#920).
    // Falls back to a plain check-and-remove where the filesystem has no kernel locks.
    let removed = remove_if_or_plain(lock_path, |current| current == content)
        .map_err(|e| ForjarError::other(format!("cannot remove lock file: {e}")))?;
    if let Some(id) = expected_id.filter(|_| !removed && lock_path.exists()) {
        return Err(ForjarError::other(format!(
            "--force-unlock {id}: {} was replaced by another lock, which stays",
            lock_path.display()
        )));
    }
    Ok(())
}

/// FJ-LOCK-001 C3 (#923): the Terraform `force-unlock <ID>` model. Removes the
/// lock at `lock_path` unless its holder is a live process on THIS host, and,
/// when `expected_id` is given, unless the lock's id differs (the operator
/// named a lock that has since been replaced). A remote holder cannot be
/// verified from here, so the named id is the operator's attestation.
pub(crate) fn force_unlock_path(
    lock_path: &Path,
    expected_id: Option<&str>,
) -> std::result::Result<(), String> {
    force_unlock_inner(lock_path, expected_id, || {}).map_err(ForjarError::into_message)
}
