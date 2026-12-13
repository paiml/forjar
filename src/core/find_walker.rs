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
    // A bind mount repeats the device number (`major:minor`, field 3) of the mount it binds.
    // The first mount with a device number is the original; later repeats are mirrors.
    let mut seen_devs: HashSet<&str> = HashSet::new();
    mountinfo
        .lines()
        .filter_map(|line| mirror_from_line(line, &mut seen_devs))
        .collect()
}

/// Returns the mount point of one `mountinfo` line when it is a mirror.
///
/// A mount is a mirror when its root is not `/`, or when its device number was seen before.
fn mirror_from_line<'a>(line: &'a str, seen_devs: &mut HashSet<&'a str>) -> Option<PathBuf> {
    let f: Vec<&str> = line.split(" - ").next()?.split_whitespace().collect();
    let (dev, r, p) = (*f.get(2)?, *f.get(3)?, *f.get(4)?);
    let repeated_dev = !seen_devs.insert(dev);
    (r != "/" || repeated_dev).then(|| decode_mount_path(p))
}

/// Decodes the octal escapes `mountinfo` uses for space, tab, newline and backslash.
fn decode_mount_path(p: &str) -> PathBuf {
    let d = p.replace("\\040", " ").replace("\\011", "\t");
    PathBuf::from(d.replace("\\012", "\n").replace("\\134", "\\"))
}

/// Walks `root` on one device, skipping `skip_mounts`, secret paths, and opaque subtrees.
///
/// A `root` that is skipped or is itself a secret path yields no entries. An unreadable
/// `root` is an error; unreadable subdirectories are skipped.
#[cfg(unix)]
pub fn walk_root(
    root: &Path,
    skip_mounts: &HashSet<PathBuf>,
) -> Result<Vec<WalkEntry>, ForjarError> {
    use std::os::unix::fs::MetadataExt;
    if skip_mounts.contains(root) || is_excluded_secret_path(root) {
        return Ok(Vec::new());
    }
    let root_dev = std::fs::symlink_metadata(root)
        .map_err(|e| ForjarError::other(format!("stat {}: {e}", root.display())))?
        .dev();
    let (mut entries, mut stack) = (Vec::new(), vec![root.to_path_buf()]);
    while let Some(dir) = stack.pop() {
        let Some(rd) = open_dir(root, &dir)? else {
            continue;
        };
        let pname = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned);
        for item in rd.flatten() {
            let path = item.path();
            if let Some((m, kind)) = visit(&path, skip_mounts, root_dev, pname.as_deref()) {
                entries.push(walk_entry(path.clone(), &dir, &m, kind));
                if kind == EntryKind::Dir {
                    stack.push(path);
                }
            }
        }
    }
    Ok(entries)
}

/// Opens one directory of the walk. An unreadable `root` is an error; any other unreadable
/// directory yields `None` so the walk skips it.
#[cfg(unix)]
fn open_dir(root: &Path, dir: &Path) -> Result<Option<std::fs::ReadDir>, ForjarError> {
    match std::fs::read_dir(dir) {
        Ok(rd) => Ok(Some(rd)),
        Err(e) if dir == root => Err(ForjarError::other(format!("read {}: {e}", root.display()))),
        Err(_) => Ok(None),
    }
}

/// Decides whether one child path is recorded: it must not be skipped or secret, its metadata
/// must be readable, and it must sit on the root's device. Returns its metadata and kind.
#[cfg(unix)]
fn visit(
    path: &Path,
    skip_mounts: &HashSet<PathBuf>,
    root_dev: u64,
    pname: Option<&str>,
) -> Option<(std::fs::Metadata, EntryKind)> {
    use std::os::unix::fs::MetadataExt;
    if skip_mounts.contains(path) || is_excluded_secret_path(path) {
        return None;
    }
    let m = std::fs::symlink_metadata(path).ok()?;
    // Device check first: entries on another device are never recorded or descended.
    if m.dev() != root_dev {
        return None;
    }
    let kind = classify(path, &m.file_type(), pname);
    Some((m, kind))
}

/// Builds the index record for one entry from its metadata.
#[cfg(unix)]
fn walk_entry(path: PathBuf, parent: &Path, m: &std::fs::Metadata, kind: EntryKind) -> WalkEntry {
    use std::os::unix::fs::MetadataExt;
    WalkEntry {
        path,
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
