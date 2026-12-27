//! #920: the one way a lock file is removed.
//!
//! Looking at a lock and then removing it are two steps. In between, another
//! forjar can clear it and take a new one, and the removal would hit that one.
//! So whoever removes a lock holds the kernel's lock on that very file, and
//! checks that the path still leads to it. As long as it does, nobody else can
//! take the file away, and no new one can appear under its name. A crash lets
//! the kernel's lock go.

use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;

/// Removes the lock at `path` if it is there and `is_it` accepts its content.
/// `false`: there is no such lock (any more), and nothing was removed.
pub(super) fn remove_if(path: &Path, is_it: impl FnOnce(&str) -> bool) -> Result<bool> {
    remove_if_observed(path, is_it, || {})
}

/// [`remove_if`] with `on_confirmed` run right before the removal.
pub(super) fn remove_if_observed(
    path: &Path,
    is_it: impl FnOnce(&str) -> bool,
    on_confirmed: impl FnOnce(),
) -> Result<bool> {
    let file = match open(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        other => other?,
    };
    file.lock()?;
    if !leads_to(path, &file)? || !is_it(&std::io::read_to_string(&file)?) {
        return Ok(false);
    }
    on_confirmed();
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        other => other.map(|()| true),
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
        Err(e) => Err(Error::new(e.kind(), format!("{}: {e}", path.display()))),
    }
}

/// Elsewhere an open file can not be replaced under its name.
#[cfg(not(unix))]
fn leads_to(path: &Path, _file: &File) -> Result<bool> {
    path.try_exists()
}
