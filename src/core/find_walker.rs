//! Same-device filesystem walker for the find index.

use crate::core::error::ForjarError;
#[cfg(unix)]
use crate::core::find_exclude::is_excluded_secret_path;
#[cfg(unix)]
use std::collections::HashMap;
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

#[path = "find_walker_stamp.rs"]
mod stamp;

pub(crate) use stamp::decode_mount_path;
pub use stamp::parse_bind_mirrors;
#[cfg(unix)]
use stamp::{
    classify, folder_id, folder_stamp, id_of, is_non_dir_entry, stamp_id, walk_entry, FolderId,
    FolderStamp,
};

/// Returns true when a directory rolls up into one opaque store entry.
pub fn is_opaque_store(name: &str, parent_name: Option<&str>) -> bool {
    matches!(name, "sccache" | "target" | "node_modules" | "overlay2")
        || (name == "objects" && parent_name == Some(".git"))
        || (name == "registry" && parent_name == Some(".cargo"))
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
/// folder that went away before that is looked at once more at the end first. Each listed
/// folder's `(dev, ino)` is checked right after listing, and end-of-walk verification checks
/// every visited folder's `(dev, ino, ctime, ctime_nsec)` (`O(dirs)` memory) to detect
/// vanished/replaced directories and unvisited subdirectories moved into a `ctime`-changed
/// directory.
///
/// Limits of a walk by path: a walk without a filesystem snapshot cannot observe entries
/// created and removed between listings, hard links added elsewhere, individual regular-file
/// or symlink moves across directories, or a concurrent rename inside a directory if the
/// filesystem's directory timestamp does not advance across the walk or changes after the
/// final check.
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
        visited_dir_ids: HashSet::new(),
        opaque_dir_ids: HashMap::new(),
        failed_dir_ids: HashMap::new(),
        reported_lost: HashSet::new(),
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
    /// Folders listed during the walk, with their `(dev, ino, ctime, ctime_nsec)` baseline.
    visited: Vec<(PathBuf, FolderStamp)>,
    /// `(dev, ino)` of every directory successfully listed from start to finish.
    visited_dir_ids: HashSet<(u64, u64)>,
    /// `(path -> (dev, ino))` of every directory recorded as an `OpaqueStore` (not descended).
    opaque_dir_ids: HashMap<PathBuf, (u64, u64)>,
    /// `(path -> (dev, ino))` for directories whose `open_folder` failed with a non-gone error.
    failed_dir_ids: HashMap<PathBuf, (u64, u64)>,
    /// Directories reported to `lost` for moving/changing, to avoid duplicate reports.
    reported_lost: HashSet<PathBuf>,
    /// True once what went away is looked at for the second time.
    again: bool,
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

    fn report_dir_changed(&mut self, dir: &Path) {
        if self.reported_lost.insert(dir.to_path_buf()) {
            (self.lost)(dir, std::io::ErrorKind::NotFound.into());
        }
    }

    /// Re-stats every listed directory at the end of the walk. Vanished or replaced directories
    /// are reported immediately; directories whose `ctime` changed while keeping `(dev, ino)` are
    /// verified with a single `read_dir` against `visited_dir_ids`.
    fn check_visited_dirs(&mut self) {
        let pre_reported = self.reported_lost.clone();
        for (dir, before) in std::mem::take(&mut self.visited) {
            if dir.ancestors().any(|a| pre_reported.contains(a)) {
                continue;
            }
            let now = folder_stamp(&dir, dir == self.root);
            if before.is_none() || now.is_none() || stamp_id(now) != stamp_id(before) {
                self.report_dir_changed(&dir);
            } else if now != before {
                self.verify_changed_dir(&dir, now);
            }
        }
    }

    /// Verifies a `ctime`-changed directory against `visited_dir_ids`; reports `dir` if any
    /// in-scope subdirectory was never visited, `read_dir` errors, or `dir` changes again.
    fn verify_changed_dir(&mut self, dir: &Path, stamp: FolderStamp) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            self.report_dir_changed(dir);
            return;
        };
        let has_unvisited = rd.into_iter().any(|item| match item {
            Ok(entry) => self.is_unvisited_dir(&entry.path()),
            Err(_) => true,
        });
        if has_unvisited || folder_stamp(dir, dir == self.root) != stamp {
            self.report_dir_changed(dir);
        }
    }

    fn is_unvisited_dir(&self, path: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        let Ok(m) = std::fs::symlink_metadata(path) else {
            return true;
        };
        if !m.file_type().is_dir() || m.dev() != self.root_dev || is_skipped(path, self.skip) {
            return false;
        }
        !self.is_seen_dir(path, (m.dev(), m.ino())) && !self.reported_lost.contains(path)
    }

    fn is_seen_dir(&self, path: &Path, id: (u64, u64)) -> bool {
        self.visited_dir_ids.contains(&id)
            || self.opaque_dir_ids.get(path) == Some(&id)
            || self.failed_dir_ids.get(path) == Some(&id)
    }

    /// Reads one folder. Only a `root` that cannot be read is an error.
    fn folder(&mut self, dir: &Path, id: FolderId) -> Result<ControlFlow<()>, ForjarError> {
        let is_root = dir == self.root;
        let before = folder_stamp(dir, is_root);
        if !is_root && before.is_none() && is_non_dir_entry(dir) {
            self.report_dir_changed(dir);
            return Ok(ControlFlow::Continue(()));
        }
        if before.is_some() && stamp_id(before) != id {
            self.missed(dir, true, id, std::io::ErrorKind::NotFound.into());
            return Ok(ControlFlow::Continue(()));
        }
        let Some(rd) = self.open_folder(dir, id, before)? else {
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

    /// Checks whether `dir` moved or became a non-directory while it was listed; otherwise records
    /// its baseline stamp and marks its `(dev, ino)` as visited.
    fn finish_folder(&mut self, dir: &Path, id: FolderId, before: FolderStamp) {
        let after_id = stamp_id(folder_stamp(dir, dir == self.root));
        if before.is_none() || stamp_id(before) != id || after_id != id {
            self.report_dir_changed(dir);
        } else {
            if let Some(pair) = id {
                self.visited_dir_ids.insert(pair);
            }
            self.visited.push((dir.to_path_buf(), before));
        }
    }

    fn open_folder(
        &mut self,
        dir: &Path,
        id: FolderId,
        before: FolderStamp,
    ) -> Result<Option<std::fs::ReadDir>, ForjarError> {
        match std::fs::read_dir(dir) {
            // Asked once it is open: another folder, or a link to one, may have taken the name.
            Ok(rd) if stamp_id(folder_stamp(dir, dir == self.root)) == id => Ok(Some(rd)),
            Err(e) if dir == self.root => {
                Err(ForjarError::other(format!("read {}: {e}", dir.display())))
            }
            other => {
                let e = other.err().unwrap_or(std::io::ErrorKind::NotFound.into());
                self.record_failed_dir(dir, id, before, &e);
                self.missed(dir, true, id, e);
                Ok(None)
            }
        }
    }

    fn record_failed_dir(
        &mut self,
        dir: &Path,
        id: FolderId,
        before: FolderStamp,
        e: &std::io::Error,
    ) {
        if let Some(pair) = id.filter(|_| !gone(e) && stamp_id(before) == id) {
            self.failed_dir_ids.insert(dir.to_path_buf(), pair);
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
                (self.lost)(dir, e);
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
                let is_file = item.file_type().is_ok_and(|t| !t.is_dir());
                self.missed(&path, false, id.filter(|_| is_file), e);
            }
        }
        ControlFlow::Continue(())
    }

    fn second_look(&mut self, path: PathBuf, listed: bool, id: FolderId) -> ControlFlow<()> {
        let parent = path.parent().unwrap_or(self.root).to_path_buf();
        match visit(&path, self.skip, self.root_dev, name_of(&parent)) {
            Ok(found) => self.second_look_found(path, &parent, listed, id, found),
            Err(e) => {
                self.missed(&path, listed, id, e);
                ControlFlow::Continue(())
            }
        }
    }

    fn second_look_found(
        &mut self,
        path: PathBuf,
        parent: &Path,
        listed: bool,
        id: FolderId,
        found: Option<(std::fs::Metadata, EntryKind)>,
    ) -> ControlFlow<()> {
        match found {
            Some((m, kind)) if !listed => return self.hand_out(path, parent, &m, kind),
            Some((m, EntryKind::Dir)) => self.requeue_dir(path, id, &m),
            _ => self.report_dir_changed(&path),
        }
        ControlFlow::Continue(())
    }

    fn requeue_dir(&mut self, path: PathBuf, id: FolderId, m: &std::fs::Metadata) {
        // Another folder has the name now: it is read, and the old one is named.
        if id_of(m) != id {
            self.report_dir_changed(&path);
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
        use std::os::unix::fs::MetadataExt;
        (self.on_entry)(walk_entry(path.clone(), parent, m, kind))?;
        if kind == EntryKind::Dir {
            self.stack.push((path, id_of(m)));
        } else if kind == EntryKind::OpaqueStore {
            self.opaque_dir_ids.insert(path, (m.dev(), m.ino()));
        }
        ControlFlow::Continue(())
    }

    /// Keeps what went away for the end. Then a file is taken for deleted when the folder it was
    /// read from is still in its place; anything else is lost.
    fn missed(&mut self, path: &Path, listed: bool, id: FolderId, e: std::io::Error) {
        if gone(&e) && !self.again {
            self.later.push((path.to_path_buf(), listed, id));
        } else if listed || !(gone(&e) && is_deleted_file(path, id)) {
            (self.lost)(path, e);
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
#[path = "find_walker_lost_tests.rs"]
mod lost_tests;

#[cfg(all(test, unix))]
#[path = "find_walker_stamp_tests.rs"]
mod stamp_tests;
