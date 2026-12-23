//! Same-device filesystem walker for the find index.

use crate::core::error::ForjarError;
#[cfg(unix)]
use crate::core::find_exclude::is_excluded_secret_path;
use std::collections::HashSet;
use std::ops::ControlFlow;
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
/// The mount point `/` is never a mirror: a btrfs subvolume root (root `/@`, mount point `/`)
/// would otherwise hide the whole filesystem from a walk of `/`.
fn mirror_from_line<'a>(line: &'a str, seen_devs: &mut HashSet<&'a str>) -> Option<PathBuf> {
    let f: Vec<&str> = line.split(" - ").next()?.split_whitespace().collect();
    let (dev, r, p) = (*f.get(2)?, *f.get(3)?, *f.get(4)?);
    let repeated_dev = !seen_devs.insert(dev);
    let mirror = r != "/" || repeated_dev;
    (mirror && p != "/").then(|| decode_mount_path(p))
}

/// Decodes the octal escapes `mountinfo` uses for space, tab, newline and backslash.
pub(crate) fn decode_mount_path(p: &str) -> PathBuf {
    let d = p.replace("\\040", " ").replace("\\011", "\t");
    PathBuf::from(d.replace("\\012", "\n").replace("\\134", "\\"))
}

/// Collects every entry `walk_each` reports.
pub fn walk_root(
    root: &Path,
    skip_mounts: &HashSet<PathBuf>,
) -> Result<Vec<WalkEntry>, ForjarError> {
    let mut entries = Vec::new();
    walk_each(root, &|p| skip_mounts.contains(p), &mut |e| {
        entries.push(e);
        ControlFlow::Continue(())
    })?;
    Ok(entries)
}

/// Hands each entry of `root` on one device to `on_entry` as it is found, without the paths
/// `skip` names, secret paths, and opaque subtrees. A `Break` from `on_entry` stops the walk.
///
/// A `root` that is skipped or is a secret path yields no entries, whether it is given as is
/// or is a symlink to a skipped or secret directory. A dangling or unreadable `root` is an
/// error; unreadable subdirectories are skipped.
#[cfg(unix)]
pub fn walk_each(
    root: &Path,
    skip: &dyn Fn(&Path) -> bool,
    on_entry: &mut dyn FnMut(WalkEntry) -> ControlFlow<()>,
) -> Result<(), ForjarError> {
    let Some(root_dev) = root_device(root, skip)? else {
        return Ok(());
    };
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Some(rd) = open_dir(root, &dir)? else {
            continue;
        };
        let pname = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned);
        for item in rd.flatten() {
            let path = item.path();
            if let Some((m, kind)) = visit(&path, skip, root_dev, pname.as_deref()) {
                if on_entry(walk_entry(path.clone(), &dir, &m, kind)).is_break() {
                    return Ok(());
                }
                if kind == EntryKind::Dir {
                    stack.push(path);
                }
            }
        }
    }
    Ok(())
}

/// Returns true when `path` is skipped or is a secret path.
#[cfg(unix)]
fn is_skipped(path: &Path, skip: &dyn Fn(&Path) -> bool) -> bool {
    skip(path) || is_excluded_secret_path(path)
}

/// Resolves the device the walk of `root` runs on. Returns `None` when the root is skipped,
/// checked both as given and after following symlinks. The device comes from the followed
/// target, because `read_dir` follows a symlinked root.
#[cfg(unix)]
fn root_device(root: &Path, skip: &dyn Fn(&Path) -> bool) -> Result<Option<u64>, ForjarError> {
    use std::os::unix::fs::MetadataExt;
    if is_skipped(root, skip) {
        return Ok(None);
    }
    let target = std::fs::canonicalize(root)
        .map_err(|e| ForjarError::other(format!("stat {}: {e}", root.display())))?;
    if is_skipped(&target, skip) {
        return Ok(None);
    }
    let m = std::fs::metadata(&target)
        .map_err(|e| ForjarError::other(format!("stat {}: {e}", root.display())))?;
    Ok(Some(m.dev()))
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
    skip: &dyn Fn(&Path) -> bool,
    root_dev: u64,
    pname: Option<&str>,
) -> Option<(std::fs::Metadata, EntryKind)> {
    use std::os::unix::fs::MetadataExt;
    if is_skipped(path, skip) {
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
pub fn walk_each(
    _root: &Path,
    _skip: &dyn Fn(&Path) -> bool,
    _on_entry: &mut dyn FnMut(WalkEntry) -> ControlFlow<()>,
) -> Result<(), ForjarError> {
    Err(ForjarError::other(
        "find walker is not supported on this platform",
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn mount_point_slash_is_never_a_mirror() {
        // A btrfs subvolume root has root "/@" and mount point "/".
        let skips = parse_bind_mirrors("30 1 0:5 /@ / rw - btrfs /dev/sdc rw\n");
        assert!(skips.is_empty());
        // A repeated device number on mount point "/" is not a mirror either.
        let skips = parse_bind_mirrors(
            "20 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
             31 20 8:1 /@ / rw - btrfs /dev/sda1 rw\n",
        );
        assert!(!skips.contains(Path::new("/")));
    }

    #[test]
    fn visit_returns_none_for_a_different_device_and_some_for_the_root_device() {
        let dir = tempfile::tempdir().unwrap();
        let child = dir.path().join("plain.txt");
        std::fs::write(&child, b"x").unwrap();
        let dev = std::fs::symlink_metadata(&child).unwrap().dev();
        let none = |_: &Path| false;
        assert!(visit(&child, &none, dev + 1, None).is_none());
        let (m, kind) = visit(&child, &none, dev, None).expect("same device is recorded");
        assert_eq!(m.dev(), dev);
        assert_eq!(kind, EntryKind::File);
    }

    #[test]
    fn opaque_store_names_are_opaque_under_any_parent() {
        assert!(is_opaque_store("sccache", None));
        assert!(is_opaque_store("target", Some("project")));
        assert!(is_opaque_store("node_modules", None));
        assert!(is_opaque_store("overlay2", Some("docker")));
        assert!(!is_opaque_store("targets", None));
        assert!(!is_opaque_store("src", Some("project")));
    }

    #[test]
    fn objects_and_registry_are_opaque_only_under_their_owner_dir() {
        assert!(is_opaque_store("objects", Some(".git")));
        assert!(!is_opaque_store("objects", Some("src")));
        assert!(!is_opaque_store("objects", None));
        assert!(is_opaque_store("registry", Some(".cargo")));
        assert!(!is_opaque_store("registry", Some(".git")));
        assert!(!is_opaque_store("registry", None));
    }

    #[test]
    fn bind_mirror_mount_points_decode_the_space_escape() {
        let mirrors = parse_bind_mirrors(concat!(
            "40 30 0:9 /srv /mnt/a\\040b rw - ext4 /dev/sdb1 rw\n",
            "41 30 0:10 /srv /srv/media\\040one rw - ext4 /dev/sdc1 rw\n",
        ));
        assert_eq!(mirrors.len(), 2, "{mirrors:?}");
        assert!(mirrors.contains(Path::new("/mnt/a b")), "{mirrors:?}");
        assert!(mirrors.contains(Path::new("/srv/media one")), "{mirrors:?}");
    }

    #[test]
    fn decode_mount_path_restores_tab_newline_and_backslash() {
        assert_eq!(
            decode_mount_path(r"/srv/x\011y"),
            PathBuf::from("/srv/x\ty")
        );
        assert_eq!(
            decode_mount_path(r"/srv/x\012y"),
            PathBuf::from("/srv/x\ny")
        );
        assert_eq!(
            decode_mount_path(r"/srv/back\134slash"),
            PathBuf::from("/srv/back\\slash")
        );
    }

    #[test]
    fn decode_mount_path_matches_whole_escapes_only() {
        // One character short of an escape, or one character off it, is left as is.
        assert_eq!(
            decode_mount_path(r"/a\04/b\041"),
            PathBuf::from(r"/a\04/b\041")
        );
        // A whole escape decodes; the digit after it stays.
        assert_eq!(decode_mount_path(r"/a\0400"), PathBuf::from("/a 0"));
        assert_eq!(decode_mount_path("/srv/media"), PathBuf::from("/srv/media"));
    }
}
