//! Same-device filesystem walker for the find index.

use crate::core::error::ForjarError;
#[cfg(unix)]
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
    mountinfo
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(" - ").next()?.split_whitespace().collect();
            let (r, p) = (*f.get(3)?, *f.get(4)?);
            (r != "/").then(|| {
                let d = p.replace("\\040", " ").replace("\\011", "\t");
                PathBuf::from(d.replace("\\012", "\n").replace("\\134", "\\"))
            })
        })
        .collect()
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
    let (mut entries, mut stack) = (Vec::new(), vec![root.to_path_buf()]);
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let pname = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned);
        for item in rd.flatten() {
            let path = item.path();
            if skip_mounts.contains(&path) || is_excluded_secret_path(&path) {
                continue;
            }
            let Ok(m) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            let kind = classify(&path, &m.file_type(), pname.as_deref());
            entries.push(WalkEntry {
                path: path.clone(),
                parent: dir.clone(),
                dev: m.dev(),
                ino: m.ino(),
                allocated_bytes: m.blocks().saturating_mul(512),
                logical_bytes: m.len(),
                nlink: m.nlink(),
                mtime: m.mtime(),
                uid: m.uid(),
                kind,
            });
            if kind == EntryKind::Dir && m.dev() == root_dev {
                stack.push(path);
            }
        }
    }
    Ok(entries)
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
