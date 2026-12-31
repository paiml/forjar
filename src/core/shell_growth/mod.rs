//! `forjar shell-growth`: refuse new bash files and more bash lines.
//!
//! This module is the judgement over two listings; `contracts/shell-growth-v1.yaml`.

use std::collections::{BTreeMap, BTreeSet};

mod blobs;
mod git;
mod kinds;
pub use blobs::{Blob, Blobs};
pub use git::{measure, Measured};
pub use kinds::{candidate, shell_shebang, Kind};

#[cfg(test)]
mod tests;

/// The bash files of one commit: path to line count.
pub type Tree = BTreeMap<Vec<u8>, usize>;

/// Renames git saw between the two commits: new path to old path.
pub type Renames = BTreeMap<Vec<u8>, Vec<u8>>;

/// One bash file of head that the merge base did not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub path: Vec<u8>,
    pub lines: usize,
    /// The old path and its line count, when it is a rename that grew
    pub from: Option<(Vec<u8>, usize)>,
}

/// The facts of one comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub base_files: usize,
    pub base_lines: usize,
    pub head_files: usize,
    pub head_lines: usize,
    pub refused: Vec<Refused>,
}

impl Report {
    /// Lines added to the total; 0 when it did not grow.
    pub fn grown(&self) -> usize {
        self.head_lines.saturating_sub(self.base_lines)
    }

    pub fn passes(&self) -> bool {
        self.refused.is_empty() && self.grown() == 0 && self.head_files <= self.base_files
    }
}

/// Compare the bash files of the merge base with those of head.
pub fn judge(base: Tree, head: Tree, renames: &Renames) -> Report {
    let mut consumed: BTreeSet<Vec<u8>> = BTreeSet::new();
    let refused = head
        .iter()
        .filter(|(path, _)| !base.contains_key(*path))
        .filter_map(|(path, lines)| {
            // Chain renames reusing an existing head path are conservatively refused.
            let from = renames
                .get(path)
                .filter(|old| !head.contains_key(*old) && !consumed.contains(*old))
                .and_then(|old| base.get(old).map(|was| (old.clone(), *was)));
            let moved = from.as_ref().is_some_and(|(_, was)| lines <= was);
            if let Some((ref old, _)) = from {
                if moved {
                    consumed.insert(old.clone());
                }
            }
            (!moved).then(|| Refused {
                path: path.clone(),
                lines: *lines,
                from,
            })
        })
        .collect();
    let base_total: u128 = base.values().map(|&n| n as u128).sum();
    let head_total: u128 = head.values().map(|&n| n as u128).sum();
    let head_lines = usize::try_from(head_total).unwrap_or(usize::MAX);
    let mut base_lines = usize::try_from(base_total).unwrap_or(usize::MAX);
    if head_total > base_total && head_lines == base_lines {
        let delta = usize::try_from(head_total - base_total).unwrap_or(usize::MAX);
        base_lines = head_lines.saturating_sub(delta.max(1));
    }
    Report {
        base_files: base.len(),
        base_lines,
        head_files: head.len(),
        head_lines,
        refused,
    }
}
