//! Same-device filesystem walker for the find index.

use crate::core::error::ForjarError;
use crate::core::find_exclude::is_excluded_secret_path;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Classification of an indexed filesystem entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    Symlink,
    OpaqueStore,
    Other,
}

/// Metadata collected for a single indexed path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkEntry {
    pub path: PathBuf,
    pub parent: PathBuf,
    pub dev: u64,
    pub ino: u64,
    pub allocated_bytes: u64,
    pub logical_bytes: u64,
    pub nlink: u64,
    pub mtime: i64,
    pub uid: u32,
    pub kind: EntryKind,
}

/// Returns true when a directory rolls up into one opaque store entry.
pub fn is_opaque_store(name: &str, parent_name: Option<&str>) -> bool {
    matches!(name, "sccache" | "target" | "node_modules" | "overlay2")
        || (name == "objects" && parent_name == Some(".git"))
        || (name == "registry" && parent_name == Some(".cargo"))
}

/// Parses `/proc/self/mountinfo` lines and returns bind-mount mirror paths.
pub fn parse_bind_mirrors(mountinfo: &str) -> HashSet<PathBuf> {
    let mut seen_devs: HashSet<&str> = HashSet::new();
    let mut mirrors = HashSet::new();
    for line in mountinfo.lines() {
        let Some(head) = line.split(" - ").next() else {
            continue;
        };
        let f: Vec<&str> = head.split_whitespace().collect();
        let (Some(dev), Some(r), Some(p)) = (f.get(2), f.get(3), f.get(4)) else {
            continue;
        };
        // A bind mount shares its source's device number. The first mount seen
        // for a device is the primary; a later one is a mirror even when it binds
        // the filesystem root (root field "/"), which `r != "/"` alone misses.
        let duplicate_dev = !seen_devs.insert(*dev);
        if *r != "/" || duplicate_dev {
            let d = p.replace("\\040", " ").replace("\\011", "\t");
            mirrors.insert(PathBuf::from(
                d.replace("\\012", "\n").replace("\\134", "\\"),
            ));
        }
    }
    mirrors
}

/// Walks `root` on one device, skipping `skip_mounts`, secret paths, and opaque subtrees.
#[cfg(unix)]
pub fn walk_root(
    root: &Path,
    skip_mounts: &HashSet<PathBuf>,
) -> Result<Vec<WalkEntry>, ForjarError> {
    use std::os::unix::fs::MetadataExt;
    let root_dev = std::fs::symlink_metadata(root)
        .map_err(|e| ForjarError::other(format!("stat {}: {e}", root.display())))?
        .dev();
    // The root gets the same skip and secret checks as every child.
    if is_skipped(root, skip_mounts) {
        return Ok(Vec::new());
    }
    let (mut entries, mut stack) = (Vec::new(), vec![root.to_path_buf()]);
    while let Some(dir) = stack.pop() {
        let Some(rd) = open_dir(&dir, root)? else {
            continue;
        };
        let pname = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned);
        for item in rd.flatten() {
            let path = item.path();
            let Some(entry) = child_entry(&path, &dir, root_dev, skip_mounts, pname.as_deref())
            else {
                continue;
            };
            if entry.kind == EntryKind::Dir {
                stack.push(path);
            }
            entries.push(entry);
        }
    }
    Ok(entries)
}

/// Builds the index entry for one child of `dir`, or `None` when the child is
/// skipped, unreadable, or on another device.
#[cfg(unix)]
fn child_entry(
    path: &Path,
    dir: &Path,
    root_dev: u64,
    skip_mounts: &HashSet<PathBuf>,
    pname: Option<&str>,
) -> Option<WalkEntry> {
    use std::os::unix::fs::MetadataExt;
    if is_skipped(path, skip_mounts) {
        return None;
    }
    let m = std::fs::symlink_metadata(path).ok()?;
    // Only same-device paths become entries, so a mount point on another
    // device is neither indexed nor descended into.
    if m.dev() != root_dev {
        return None;
    }
    let kind = classify(path, &m.file_type(), pname);
    Some(entry_from_metadata(path, dir, &m, kind))
}

/// True when a path is a skipped mount or a secret path.
#[cfg(unix)]
fn is_skipped(path: &Path, skip_mounts: &HashSet<PathBuf>) -> bool {
    skip_mounts.contains(path) || is_excluded_secret_path(path)
}

/// Opens a directory. An unreadable root is an error; an unreadable
/// subdirectory yields `None` so one denied directory does not stop a
/// whole-host walk.
#[cfg(unix)]
fn open_dir(dir: &Path, root: &Path) -> Result<Option<std::fs::ReadDir>, ForjarError> {
    match std::fs::read_dir(dir) {
        Ok(rd) => Ok(Some(rd)),
        Err(e) if dir == root => Err(ForjarError::other(format!("read {}: {e}", root.display()))),
        Err(_) => Ok(None),
    }
}

/// Builds the index entry for one path from its metadata.
#[cfg(unix)]
fn entry_from_metadata(
    path: &Path,
    parent: &Path,
    m: &std::fs::Metadata,
    kind: EntryKind,
) -> WalkEntry {
    use std::os::unix::fs::MetadataExt;
    WalkEntry {
        path: path.to_path_buf(),
        parent: parent.to_path_buf(),
        dev: m.dev(),
        ino: m.ino(),
        allocated_bytes: m.blocks().saturating_mul(512),
        logical_bytes: m.len(),
        nlink: m.nlink(),
        mtime: m.mtime(),
        uid: m.uid(),
        kind,
    }
}

#[cfg(unix)]
fn classify(path: &Path, ft: &std::fs::FileType, pname: Option<&str>) -> EntryKind {
    if ft.is_symlink() {
        return EntryKind::Symlink;
    }
    if ft.is_file() {
        return EntryKind::File;
    }
    if !ft.is_dir() {
        return EntryKind::Other;
    }
    let n = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if is_opaque_store(n, pname) {
        EntryKind::OpaqueStore
    } else {
        EntryKind::Dir
    }
}

/// Non-Unix stub: the walker requires Unix device/inode metadata.
#[cfg(not(unix))]
pub fn walk_root(
    _root: &Path,
    _skip_mounts: &HashSet<PathBuf>,
) -> Result<Vec<WalkEntry>, ForjarError> {
    Err(ForjarError::other(
        "find walker is not supported on this platform",
    ))
}
