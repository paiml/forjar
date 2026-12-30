//! Cross-filesystem fallback for `provider_exec::atomic_move_to_store`.
//!
//! When staging and the store live on different filesystems (`EXDEV`), copies
//! the staged tree into a private sibling directory inside the store entry's
//! parent using FD-relative `*at` operations on Unix, strips special mode bits
//! (`0o7000`), syncs copied files and directories, atomically renames the
//! sibling into place, and removes only the original staging folder.

use super::provider_exec::{folder_id, remove_staging};
use std::path::{Path, PathBuf};

const MAX_COPY_DEPTH: usize = 64;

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
        err.raw_os_error() == Some(nix::errno::Errno::EXDEV as i32)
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

    sync_dir(parent).map_err(|e| format!("sync store entry dir {}: {e}", parent.display()))?;
    remove_staging(staging, made);
    Ok(())
}

fn try_create_sibling(
    parent: &Path,
    pid: u32,
    nanos: u128,
    seq: u64,
) -> std::io::Result<Option<PathBuf>> {
    let sibling = parent.join(format!(".forjar-move-{pid}-{nanos}-{seq}"));
    match create_private_dir(&sibling) {
        Ok(()) => Ok(Some(sibling)),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(None),
        Err(e) => Err(e),
    }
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
        if let Some(sibling) = try_create_sibling(parent, pid, nanos, seq)? {
            return Ok(sibling);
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

#[cfg(unix)]
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let mut builder = std::fs::DirBuilder::new();
    builder.mode(0o700);
    builder.create(path)
}

#[cfg(not(unix))]
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().create(path)
}

#[cfg(unix)]
fn sync_dir(path: &Path) -> std::io::Result<()> {
    use nix::fcntl::{open, OFlag};
    use nix::sys::stat::Mode;
    let flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC;
    let fd = open(path, flags, Mode::empty()).map_err(std::io::Error::from)?;
    std::fs::File::from(fd).sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
mod unix_copy {
    use super::MAX_COPY_DEPTH;
    use nix::dir::Dir;
    use nix::fcntl::{open, openat, readlinkat, AtFlags, OFlag};
    use nix::sys::stat::{fchmod, fstat, fstatat, mkdirat, Mode, SFlag};
    use nix::unistd::symlinkat;
    use std::ffi::{CStr, CString};
    use std::os::fd::{AsFd, OwnedFd};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    const DIR_FLAGS: OFlag = OFlag::O_RDONLY
        .union(OFlag::O_DIRECTORY)
        .union(OFlag::O_NOFOLLOW)
        .union(OFlag::O_CLOEXEC);

    fn mask_mode(raw: nix::sys::stat::mode_t) -> Mode {
        Mode::from_bits_truncate(raw) & (Mode::S_IRWXU | Mode::S_IRWXG | Mode::S_IRWXO)
    }

    pub(super) fn copy_dir_contents(src: &Path, dst: &Path) -> std::io::Result<()> {
        let src_clean: std::path::PathBuf = src.components().collect();
        let src_fd = open(&src_clean, DIR_FLAGS, Mode::empty()).map_err(std::io::Error::from)?;
        let src_stat = fstat(&src_fd).map_err(std::io::Error::from)?;
        let src_mode = mask_mode(src_stat.st_mode);
        let mut src_dir = Dir::from_fd(src_fd).map_err(std::io::Error::from)?;
        let dst_fd = open(dst, DIR_FLAGS, Mode::empty()).map_err(std::io::Error::from)?;
        copy_dir_fd(&mut src_dir, src_mode, dst_fd, 0)
    }

    fn collect_child_names(src_dir: &mut Dir) -> std::io::Result<Vec<CString>> {
        let mut names = Vec::new();
        for entry in src_dir.iter() {
            let entry = entry.map_err(std::io::Error::from)?;
            let name = entry.file_name();
            if name.to_bytes() != b"." && name.to_bytes() != b".." {
                names.push(name.to_owned());
            }
        }
        Ok(names)
    }

    fn copy_dir_fd(
        src_dir: &mut Dir,
        src_mode: Mode,
        dst_fd: OwnedFd,
        depth: usize,
    ) -> std::io::Result<()> {
        if depth > MAX_COPY_DEPTH {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "directory nesting depth exceeded maximum limit",
            ));
        }
        let names = collect_child_names(src_dir)?;
        for name in &names {
            copy_entry_at(src_dir, &dst_fd, name, depth)?;
        }
        fchmod(&dst_fd, src_mode).map_err(std::io::Error::from)?;
        std::fs::File::from(dst_fd).sync_all()?;
        Ok(())
    }

    fn copy_entry_at(
        src_dir: &Dir,
        dst_fd: &OwnedFd,
        name: &CStr,
        depth: usize,
    ) -> std::io::Result<()> {
        let st =
            fstatat(src_dir, name, AtFlags::AT_SYMLINK_NOFOLLOW).map_err(std::io::Error::from)?;
        match SFlag::from_bits_truncate(st.st_mode) & SFlag::S_IFMT {
            SFlag::S_IFLNK => {
                let target = readlinkat(src_dir, name).map_err(std::io::Error::from)?;
                symlinkat(target.as_os_str(), dst_fd, name).map_err(std::io::Error::from)
            }
            SFlag::S_IFDIR => copy_subdir_at(src_dir, dst_fd, name, depth),
            SFlag::S_IFREG => copy_file_at(src_dir, dst_fd, name),
            _ => Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                format!("unsupported file type for {}", name.to_string_lossy()),
            )),
        }
    }

    fn copy_subdir_at(
        src_dir: &Dir,
        dst_fd: &OwnedFd,
        name: &CStr,
        depth: usize,
    ) -> std::io::Result<()> {
        mkdirat(dst_fd, name, Mode::S_IRWXU).map_err(std::io::Error::from)?;
        let child_src_fd =
            openat(src_dir, name, DIR_FLAGS, Mode::empty()).map_err(std::io::Error::from)?;
        let child_stat = fstat(&child_src_fd).map_err(std::io::Error::from)?;
        let child_mode = mask_mode(child_stat.st_mode);
        let mut child_src_dir = Dir::from_fd(child_src_fd).map_err(std::io::Error::from)?;
        let child_dst_fd =
            openat(dst_fd, name, DIR_FLAGS, Mode::empty()).map_err(std::io::Error::from)?;
        copy_dir_fd(&mut child_src_dir, child_mode, child_dst_fd, depth + 1)
    }

    fn copy_file_at(src_dir: &Dir, dst_fd: &OwnedFd, name: &CStr) -> std::io::Result<()> {
        let read_flags = OFlag::O_RDONLY
            | OFlag::O_NOFOLLOW
            | OFlag::O_NONBLOCK
            | OFlag::O_NOCTTY
            | OFlag::O_CLOEXEC;
        let src_fd = openat(src_dir.as_fd(), name, read_flags, Mode::empty())
            .map_err(std::io::Error::from)?;
        let mut reader = std::fs::File::from(src_fd);
        let opened_meta = reader.metadata()?;
        if !opened_meta.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("source {} is not a regular file", name.to_string_lossy()),
            ));
        }

        let write_flags =
            OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
        let dst_file_fd = openat(
            dst_fd.as_fd(),
            name,
            write_flags,
            Mode::S_IRUSR | Mode::S_IWUSR,
        )
        .map_err(std::io::Error::from)?;
        let mut writer = std::fs::File::from(dst_file_fd);
        std::io::copy(&mut reader, &mut writer)?;
        let safe_mode = opened_meta.permissions().mode() & 0o777;
        writer.set_permissions(std::fs::Permissions::from_mode(safe_mode))?;
        writer.sync_all()?;
        Ok(())
    }
}

#[cfg(unix)]
fn copy_dir_contents(src: &Path, dst: &Path) -> std::io::Result<()> {
    unix_copy::copy_dir_contents(src, dst)
}

#[cfg(not(unix))]
fn copy_dir_contents(src: &Path, dst: &Path) -> std::io::Result<()> {
    let src_clean: PathBuf = src.components().collect();
    copy_dir_recursive(&src_clean, dst, 0)
}

#[cfg(not(unix))]
fn copy_dir_recursive(src: &Path, dst: &Path, depth: usize) -> std::io::Result<()> {
    if depth > MAX_COPY_DEPTH {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "directory nesting depth exceeded maximum limit",
        ));
    }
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
        copy_entry_non_unix(&entry.path(), &child_dst, depth)?;
    }
    std::fs::set_permissions(dst, src_meta.permissions())?;
    Ok(())
}

#[cfg(not(unix))]
fn copy_entry_non_unix(src: &Path, dst: &Path, depth: usize) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(src)?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "symlinks not supported on this platform",
        ))
    } else if ft.is_dir() {
        create_private_dir(dst)?;
        copy_dir_recursive(src, dst, depth + 1)
    } else if ft.is_file() {
        let mut reader = std::fs::File::open(src)?;
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dst)?;
        std::io::copy(&mut reader, &mut writer)?;
        writer.sync_data()?;
        std::fs::set_permissions(dst, meta.permissions())?;
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!("unsupported file type at {}", src.display()),
        ))
    }
}
