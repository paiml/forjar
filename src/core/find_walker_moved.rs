//! Finds the folders that were moved into a folder the walk had already read.

use super::*;

/// How often the folders that changed since they were read are read again.
pub(super) const ROUNDS: usize = 3;

/// Which folder it is, and when its names last changed; `None` when that is too fresh to trust: a
/// second change in the same tick of the clock would not show. Nobody can set this time back.
pub(super) type Stamp = Option<(u64, u64, i64, i64)>;

pub(super) fn stamp(m: &std::fs::Metadata) -> Stamp {
    use std::os::unix::fs::MetadataExt;
    let now = std::time::UNIX_EPOCH.elapsed().ok()?.as_secs() as i64;
    (m.ctime() + 1 < now).then(|| (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))
}

impl Walk<'_> {
    /// The folder at `dir` now. Only the root may be a link.
    pub(super) fn folder_at(&self, dir: &Path) -> Option<std::fs::Metadata> {
        let found = match dir == self.root {
            true => std::fs::metadata(dir),
            false => std::fs::symlink_metadata(dir),
        };
        found.ok().filter(std::fs::Metadata::is_dir)
    }

    /// The folders that are not as they were when they were read. One that is gone is left out:
    /// what it held was handed out, or named, and its new name shows in the folder it is in now.
    pub(super) fn changed(&self) -> Vec<PathBuf> {
        let is_other = |dir: &Path, was: &Stamp| {
            let now = self.folder_at(dir);
            now.is_some_and(|m| was.is_none() || stamp(&m) != *was)
        };
        let read = self.read.iter().filter(|(dir, was)| is_other(dir, was));
        read.map(|(dir, _)| dir.clone()).collect()
    }

    /// Reads a changed folder again, and hands out each folder in it that was not seen yet.
    pub(super) fn moved_in(&mut self, dir: &Path) -> ControlFlow<()> {
        // Asked before it is opened: a change after that shows in the next round.
        let Some(m) = self.folder_at(dir) else {
            return ControlFlow::Continue(());
        };
        self.read.insert(dir.to_path_buf(), stamp(&m));
        let rd = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) if gone(&e) => return ControlFlow::Continue(()),
            Err(e) => {
                (self.lost)(dir, e);
                return ControlFlow::Continue(());
            }
        };
        for item in rd {
            match item {
                Ok(item) if item.file_type().is_ok_and(|t| !t.is_dir()) => {}
                Ok(item) => self.newcomer(item.path(), dir)?,
                Err(e) => (self.lost)(dir, e),
            }
        }
        ControlFlow::Continue(())
    }

    fn newcomer(&mut self, path: PathBuf, dir: &Path) -> ControlFlow<()> {
        let is_new = |m: &std::fs::Metadata| id_of(m).is_some_and(|id| !self.seen.contains(&id));
        if !std::fs::symlink_metadata(&path).is_ok_and(|m| is_new(&m)) {
            return ControlFlow::Continue(());
        }
        match visit(&path, self.skip, self.root_dev, name_of(dir)) {
            // Its name was handed out for the folder that had it before.
            Ok(Some((m, EntryKind::Dir))) if self.read.contains_key(&path) => {
                self.keep(path, &m);
                ControlFlow::Continue(())
            }
            Ok(Some((m, kind))) => self.hand_out(path, dir, &m, kind),
            // What went away again shows as a change of `dir`.
            _ => ControlFlow::Continue(()),
        }
    }
}
