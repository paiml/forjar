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

/// Like `walk_all`, without a word about what could not be read.
#[cfg(unix)]
pub fn walk_each(
    root: &Path,
    skip: &dyn Fn(&Path) -> bool,
    on_entry: &mut dyn FnMut(WalkEntry) -> ControlFlow<()>,
) -> Result<(), ForjarError> {
    walk_all(root, skip, on_entry, &mut |_, _| {})
}

/// Hands each entry of `root` on one device to `on_entry` as it is found, without the paths
/// `skip` names, secret paths, and opaque subtrees. A `Break` from `on_entry` stops the walk.
///
/// A `root` that is skipped or is a secret path yields no entries, whether it is given as is
/// or is a symlink to a skipped or secret directory. A dangling or unreadable `root` is an
/// error. What else cannot be read, or changed place while it was read, goes to `lost`; a
/// folder that went away before that is looked at once more at the end first, and every listed
/// folder's `(dev, ino, ctime, ctime_nsec)` is checked after listing and again at the end of
/// the walk so concurrent moves and renames are reported to `lost`.
///
/// Limits of a walk by path: a walk without a filesystem snapshot cannot observe entries
/// created and removed between listings, hard links added elsewhere, or a concurrent rename
/// inside a directory if the filesystem's directory timestamp does not advance across the walk
/// or changes after the final check.
#[cfg(unix)]
pub fn walk_all(
    root: &Path,
    skip: &dyn Fn(&Path) -> bool,
    on_entry: &mut dyn FnMut(WalkEntry) -> ControlFlow<()>,
    lost: &mut dyn FnMut(&Path, std::io::Error),
) -> Result<(), ForjarError> {
    let Some(root_dev) = root_device(root, skip)? else {
        return Ok(());
    };
    let mut walk = Walk {
        root,
        root_dev,
        skip,
        on_entry,
        lost,
        stack: vec![(root.to_path_buf(), folder_id(root))],
        later: Vec::new(),
        visited: Vec::new(),
        reported_lost: HashSet::new(),
        accounted_parents: HashSet::new(),
        any_lost: false,
        again: false,
    };
    walk.run().map(|_| ())
}

/// One walk: what is still to be read, and whom it tells.
#[cfg(unix)]
struct Walk<'a> {
    root: &'a Path,
    root_dev: u64,
    skip: &'a dyn Fn(&Path) -> bool,
    on_entry: &'a mut dyn FnMut(WalkEntry) -> ControlFlow<()>,
    lost: &'a mut dyn FnMut(&Path, std::io::Error),
    /// Folders to be read, each as it was when it was handed out.
    stack: Vec<(PathBuf, FolderId)>,
    /// What went away under the walk, to be looked at once more at the end: true for a folder that
    /// was handed out, with what it was then; else false, for a file with the folder it was in.
    later: Vec<(PathBuf, bool, FolderId)>,
    /// Folders listed during the walk, with their `(dev, ino, ctime, ctime_nsec)` before `read_dir`.
    visited: Vec<(PathBuf, FolderStamp)>,
    /// Directories already reported to `lost`, to avoid duplicate reports on the final check.
    reported_lost: HashSet<PathBuf>,
    /// Parent directories whose ctime change is already accounted for by a child in `later`.
    accounted_parents: HashSet<PathBuf>,
    /// True once any path has been reported to `lost`.
    any_lost: bool,
    /// True once what went away is looked at for the second time.
    again: bool,
}

/// Device and inode of a folder, if it could be asked.
#[cfg(unix)]
type FolderId = Option<(u64, u64)>;

/// Metadata stamp of a folder: `(dev, ino, ctime, ctime_nsec)`.
#[cfg(unix)]
type FolderStamp = Option<(u64, u64, i64, i64)>;

#[cfg(unix)]
fn folder_id(dir: &Path) -> FolderId {
    std::fs::metadata(dir).ok().and_then(|m| id_of(&m))
}

#[cfg(unix)]
fn id_of(m: &std::fs::Metadata) -> FolderId {
    use std::os::unix::fs::MetadataExt;
    Some((m.dev(), m.ino()))
}

#[cfg(unix)]
fn folder_stamp(dir: &Path) -> FolderStamp {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(dir).ok()?;
    Some((m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))
}

#[cfg(unix)]
fn stamp_id(stamp: FolderStamp) -> FolderId {
    stamp.map(|(dev, ino, ..)| (dev, ino))
}

#[cfg(unix)]
impl Walk<'_> {
    fn run(&mut self) -> Result<ControlFlow<()>, ForjarError> {
        loop {
            while let Some((dir, id)) = self.stack.pop() {
                if self.folder(&dir, id)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
            if self.again {
                self.check_visited_dirs();
                return Ok(ControlFlow::Continue(()));
            }
            self.again = true;
            for (path, listed, id) in std::mem::take(&mut self.later) {
                if self.second_look(path, listed, id).is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
        }
    }

    fn report_lost(&mut self, path: &Path, err: std::io::Error) {
        self.any_lost = true;
        for ancestor in path.ancestors().skip(1) {
            self.accounted_parents.insert(ancestor.to_path_buf());
        }
        (self.lost)(path, err);
    }

    fn report_dir_changed(&mut self, dir: &Path) {
        if self.reported_lost.insert(dir.to_path_buf()) {
            self.report_lost(dir, std::io::ErrorKind::NotFound.into());
        }
    }

    /// Re-stats every listed directory at the end of the walk; reports any directory whose
    /// `(dev, ino)` changed (replaced), disappeared when nothing else was lost, or whose
    /// `(ctime, ctime_nsec)` changed without an already-accounted child in `later`.
    fn check_visited_dirs(&mut self) {
        for (dir, before) in std::mem::take(&mut self.visited) {
            let now = folder_stamp(&dir);
            if now == before {
                continue;
            }
            let same_dir = stamp_id(now) == stamp_id(before);
            let replaced = !same_dir && now.is_some();
            let unaccounted_ctime = same_dir && !self.accounted_parents.contains(&dir);
            if replaced || unaccounted_ctime || (now.is_none() && !self.any_lost) {
                self.report_dir_changed(&dir);
            }
        }
    }

    /// Reads one folder. Only a `root` that cannot be read is an error.
    fn folder(&mut self, dir: &Path, id: FolderId) -> Result<ControlFlow<()>, ForjarError> {
        let before = folder_stamp(dir);
        let Some(rd) = self.open_folder(dir, id)? else {
            return Ok(ControlFlow::Continue(()));
        };
        for item in rd {
            if self.visit_entry(dir, id, item).is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        self.finish_folder(dir, id, before);
        Ok(ControlFlow::Continue(()))
    }

    /// Checks whether `dir` moved while it was listed; otherwise queues it for final stamp check.
    fn finish_folder(&mut self, dir: &Path, id: FolderId, before: FolderStamp) {
        if folder_id(dir) != id {
            self.report_dir_changed(dir);
        } else {
            self.visited.push((dir.to_path_buf(), before));
        }
    }

    fn open_folder(
        &mut self,
        dir: &Path,
        id: FolderId,
    ) -> Result<Option<std::fs::ReadDir>, ForjarError> {
        match std::fs::read_dir(dir) {
            // Asked once it is open: another folder, or a link to one, may have taken the name.
            Ok(rd) if folder_id(dir) == id => Ok(Some(rd)),
            Err(e) if dir == self.root => {
                Err(ForjarError::other(format!("read {}: {e}", dir.display())))
            }
            other => {
                let e = other.err().unwrap_or(std::io::ErrorKind::NotFound.into());
                self.missed(dir, true, id, e);
                Ok(None)
            }
        }
    }

    fn visit_entry(
        &mut self,
        dir: &Path,
        id: FolderId,
        item: std::io::Result<std::fs::DirEntry>,
    ) -> ControlFlow<()> {
        match item {
            Ok(item) => self.child(dir, id, &item),
            Err(e) => {
                self.report_lost(dir, e);
                ControlFlow::Continue(())
            }
        }
    }

    fn child(&mut self, dir: &Path, id: FolderId, item: &std::fs::DirEntry) -> ControlFlow<()> {
        let path = item.path();
        match visit(&path, self.skip, self.root_dev, name_of(dir)) {
            Ok(Some((m, kind))) => return self.hand_out(path, dir, &m, kind),
            Ok(None) => {}
            Err(e) => {
                let file = item.file_type().is_ok_and(|t| !t.is_dir());
                self.missed(&path, false, id.filter(|_| file), e);
            }
        }
        ControlFlow::Continue(())
    }

    fn second_look(&mut self, path: PathBuf, listed: bool, id: FolderId) -> ControlFlow<()> {
        let parent = path.parent().unwrap_or(self.root).to_path_buf();
        match visit(&path, self.skip, self.root_dev, name_of(&parent)) {
            Ok(Some((m, kind))) if !listed => return self.hand_out(path, &parent, &m, kind),
            Ok(Some((m, EntryKind::Dir))) => self.requeue_dir(path, id, &m),
            Ok(_) => self.report_lost(&path, std::io::ErrorKind::NotFound.into()),
            Err(e) => self.missed(&path, listed, id, e),
        }
        ControlFlow::Continue(())
    }

    fn requeue_dir(&mut self, path: PathBuf, id: FolderId, m: &std::fs::Metadata) {
        // Another folder has the name now: it is read, and the old one is named.
        if id_of(m) != id {
            self.report_lost(&path, std::io::ErrorKind::NotFound.into());
        }
        self.stack.push((path, id_of(m)));
    }

    /// Hands out the entry and keeps a folder to be read.
    fn hand_out(
        &mut self,
        path: PathBuf,
        parent: &Path,
        m: &std::fs::Metadata,
        kind: EntryKind,
    ) -> ControlFlow<()> {
        (self.on_entry)(walk_entry(path.clone(), parent, m, kind))?;
        if kind == EntryKind::Dir {
            self.stack.push((path, id_of(m)));
        }
        ControlFlow::Continue(())
    }

    /// Keeps what went away for the end. Then a file is taken for deleted when the folder it was
    /// read from is still in its place; anything else is lost.
    fn missed(&mut self, path: &Path, listed: bool, id: FolderId, e: std::io::Error) {
        if let Some(parent) = path.parent() {
            self.accounted_parents.insert(parent.to_path_buf());
        }
        if gone(&e) && !self.again {
            self.later.push((path.to_path_buf(), listed, id));
        } else if listed || !(gone(&e) && is_deleted_file(path, id)) {
            self.report_lost(path, e);
        }
    }
}

#[cfg(unix)]
fn name_of(dir: &Path) -> Option<&str> {
    dir.file_name().and_then(|n| n.to_str())
}

/// True when the path is no longer there, or a folder of it is no folder any more.
#[cfg(unix)]
pub(crate) fn gone(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    matches!(e.kind(), NotFound | NotADirectory)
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

/// Decides whether one child path is recorded: it must not be skipped or secret, and it must sit
/// on the root's device. Returns its metadata and kind, or why the metadata cannot be read.
#[cfg(unix)]
fn visit(
    path: &Path,
    skip: &dyn Fn(&Path) -> bool,
    root_dev: u64,
    pname: Option<&str>,
) -> std::io::Result<Option<(std::fs::Metadata, EntryKind)>> {
    use std::os::unix::fs::MetadataExt;
    if is_skipped(path, skip) {
        return Ok(None);
    }
    let m = std::fs::symlink_metadata(path)?;
    // Device check first: entries on another device are never recorded or descended.
    if m.dev() != root_dev {
        return Ok(None);
    }
    let kind = classify(path, &m.file_type(), pname);
    Ok(Some((m, kind)))
}

#[cfg(unix)]
fn is_deleted_file(path: &Path, id: FolderId) -> bool {
    // Asked once more after the folder, which may have come back only now.
    id.is_some()
        && path.parent().and_then(folder_id) == id
        && std::fs::symlink_metadata(path).is_err_and(|e| gone(&e))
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
        assert!(visit(&child, &none, dev + 1, None).unwrap().is_none());
        let seen = visit(&child, &none, dev, None).unwrap();
        let (m, kind) = seen.expect("same device is recorded");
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

#[cfg(all(test, unix))]
#[path = "find_walker_lost_tests.rs"]
mod lost_tests;
