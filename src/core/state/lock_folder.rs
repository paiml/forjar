//! The folder of a lock file. A restore can remove it at any time (#920).

use std::io::ErrorKind::{AlreadyExists, NotFound};
use std::path::Path;

/// Outcome of an atomic lock-file creation attempt.
pub(super) enum LockAcquireError {
    /// The lock file already exists (lost the race or a held/stale lock).
    AlreadyExists,
    /// A non-recoverable I/O error (already formatted for the caller).
    Io(String),
    /// The folder went away: worth another try.
    FolderGone(String),
}

impl LockAcquireError {
    pub fn of(what: &str, e: std::io::Error) -> Self {
        let text = format!("cannot {what}: {e}");
        match e.kind() {
            // What `create_dir_all` says when the folder goes away in between.
            NotFound | AlreadyExists => Self::FolderGone(text),
            _ => Self::Io(text),
        }
    }
}

pub(super) fn make_folder(lock_path: &Path) -> Result<(), LockAcquireError> {
    let dir = lock_path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| LockAcquireError::of("create the lock's folder", e))
}
