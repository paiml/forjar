//! Bind-mount mirror parsing and Unix directory metadata stamps for `find_walker`.

use std::collections::HashSet;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

/// Device and inode of a folder, if it could be asked.
#[cfg(unix)]
pub(super) type FolderId = Option<(u64, u64)>;

/// Metadata stamp of a folder: `(dev, ino, ctime, ctime_nsec)`.
#[cfg(unix)]
pub(super) type FolderStamp = Option<(u64, u64, i64, i64)>;

#[cfg(unix)]
pub(super) fn folder_id(dir: &Path) -> FolderId {
    std::fs::metadata(dir).ok().and_then(|m| id_of(&m))
}

#[cfg(unix)]
pub(super) fn id_of(m: &std::fs::Metadata) -> FolderId {
    use std::os::unix::fs::MetadataExt;
    Some((m.dev(), m.ino()))
}

#[cfg(unix)]
pub(super) fn folder_stamp(dir: &Path, is_root: bool) -> FolderStamp {
    use std::os::unix::fs::MetadataExt;
    let m = if is_root {
        std::fs::metadata(dir).ok()?
    } else {
        std::fs::symlink_metadata(dir).ok()?
    };
    if !m.file_type().is_dir() {
        return None;
    }
    Some((m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))
}

#[cfg(unix)]
pub(super) fn is_non_dir_entry(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_dir())
}

/// Returns true when `path` is classified as an opaque store at its current name and parent.
#[cfg(unix)]
pub(super) fn is_opaque_path(path: &Path) -> bool {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let parent = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str());
    super::is_opaque_store(name, parent)
}

/// Builds the index record for one entry from its metadata.
#[cfg(unix)]
pub(super) fn walk_entry(
    path: PathBuf,
    parent: &Path,
    m: &std::fs::Metadata,
    kind: super::EntryKind,
) -> super::WalkEntry {
    use std::os::unix::fs::MetadataExt;
    super::WalkEntry {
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
pub(super) fn classify(
    path: &Path,
    ft: &std::fs::FileType,
    pname: Option<&str>,
) -> super::EntryKind {
    if ft.is_symlink() {
        return super::EntryKind::Symlink;
    }
    if ft.is_file() {
        return super::EntryKind::File;
    }
    if !ft.is_dir() {
        return super::EntryKind::Other;
    }
    let n = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if super::is_opaque_store(n, pname) {
        super::EntryKind::OpaqueStore
    } else {
        super::EntryKind::Dir
    }
}

#[cfg(unix)]
pub(super) fn stamp_id(stamp: FolderStamp) -> FolderId {
    stamp.map(|(dev, ino, ..)| (dev, ino))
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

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
