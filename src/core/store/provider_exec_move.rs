//! Cross-filesystem fallback for `provider_exec::atomic_move_to_store`.
//!
//! When staging and the store live on different filesystems (`EXDEV`), copies
//! the staged tree into a private sibling directory inside the store entry's
//! parent, atomically renames that sibling into place, and removes only the
//! original staging folder.

use super::provider_exec::{folder_id, remove_staging};
use std::path::{Path, PathBuf};

/// Rename `staging` to `target`, falling back to a same-filesystem copy +
/// atomic rename when `rename` fails with `EXDEV`.
pub(super) fn atomic_move_to_store_with(
    staging: &Path,
    target: &Path,
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create store entry dir {}: {e}", parent.display()))?;
    }
    match rename(staging, target) {
        Ok(()) => Ok(()),
        Err(e) if is_cross_device(&e) => move_across_devices(staging, target, rename),
        Err(e) => Err(format!(
            "atomic move {} → {}: {e}",
            staging.display(),
            target.display()
        )),
    }
}

fn is_cross_device(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::CrossesDevices {
        return true;
    }
    #[cfg(unix)]
    {
        err.raw_os_error() == Some(18)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Cross-filesystem fallback: copy into a sibling temp dir on the store's
/// filesystem, atomically rename into `target`, then remove only `staging`.
fn move_across_devices(
    staging: &Path,
    target: &Path,
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let made = folder_id(staging);
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let sibling = create_sibling_temp(parent)
        .map_err(|e| format!("create store staging dir in {}: {e}", parent.display()))?;
    let sibling_id = folder_id(&sibling);

    if let Err(e) = copy_dir_contents(staging, &sibling) {
        remove_staging(&sibling, sibling_id);
        return Err(format!(
            "cross-device copy {} → {}: {e}",
            staging.display(),
            target.display()
        ));
    }

    if let Err(e) = rename(&sibling, target) {
        remove_staging(&sibling, sibling_id);
        return Err(format!(
            "atomic move {} → {}: {e}",
            staging.display(),
            target.display()
        ));
    }

    remove_staging(staging, made);
    Ok(())
}

/// Create a unique private (`0o700`) temporary directory inside `parent`,
/// retrying on `AlreadyExists` collisions.
fn create_sibling_temp(parent: &Path) -> std::io::Result<PathBuf> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());

    for _ in 0..64 {
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let sibling = parent.join(format!(".forjar-move-{pid}-{nanos}-{seq}"));
        match create_private_dir(&sibling) {
            Ok(()) => return Ok(sibling),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!(
            "exhausted temporary directory names in {}",
            parent.display()
        ),
    ))
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

/// Recursively copy `src`'s entries into existing directory `dst`, preserving
/// file contents, permissions, symlinks, and empty directories. Refuses to
/// dereference a non-directory (such as a symlink) at `src`.
fn copy_dir_contents(src: &Path, dst: &Path) -> std::io::Result<()> {
    let src_meta = std::fs::symlink_metadata(src)?;
    if !src_meta.file_type().is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("source {} is not a directory", src.display()),
        ));
    }
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let child_dst = dst.join(entry.file_name());
        copy_entry(&entry.path(), &child_dst)?;
    }
    std::fs::set_permissions(dst, src_meta.permissions())?;
    Ok(())
}

fn copy_entry(src: &Path, dst: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(src)?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        let link_target = std::fs::read_link(src)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&link_target, dst)?;
        #[cfg(not(unix))]
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "symlinks not supported on this platform",
        ));
        Ok(())
    } else if ft.is_dir() {
        create_private_dir(dst)?;
        copy_dir_contents(src, dst)
    } else if ft.is_file() {
        copy_regular_file(src, dst)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!("unsupported file type at {}", src.display()),
        ))
    }
}

#[cfg(unix)]
fn copy_regular_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    use nix::fcntl::OFlag;
    use std::os::unix::fs::OpenOptionsExt;

    let flags = (OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK).bits();
    let mut reader = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(src)?;
    let opened_meta = reader.metadata()?;
    if !opened_meta.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("source {} is not a regular file", src.display()),
        ));
    }
    let mut writer = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dst)?;
    std::io::copy(&mut reader, &mut writer)?;
    writer.set_permissions(opened_meta.permissions())?;
    Ok(())
}

#[cfg(not(unix))]
fn copy_regular_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(src)?;
    std::fs::copy(src, dst)?;
    std::fs::set_permissions(dst, meta.permissions())?;
    Ok(())
}
