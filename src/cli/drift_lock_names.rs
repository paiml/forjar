//! forjar#585: a drift verdict names the lock file(s) it was read from.
//!
//! With more than one lock tree for one machine, "the same" command at the same
//! commit gives different counts, and nothing in the output said why.

use crate::core::types::StateLock;
use std::path::{Path, PathBuf};

fn absolute(p: PathBuf) -> PathBuf {
    std::fs::canonicalize(&p)
        .unwrap_or_else(|_| std::env::current_dir().map(|c| c.join(&p)).unwrap_or(p))
}

/// Resolved absolute lock path for every machine whose lock was loaded.
pub(super) fn resolved_lock_files(state_dir: &Path, locks: &[(String, StateLock)]) -> Vec<String> {
    locks
        .iter()
        .map(|(m, _)| {
            absolute(crate::core::state::lock_file_path(state_dir, m))
                .display()
                .to_string()
        })
        .collect()
}

/// The one line a text verdict prints.
pub(super) fn describe(files: &[String]) -> String {
    if files.is_empty() {
        "  lock: none found".to_string()
    } else {
        format!("  lock: {}", files.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_each_lock_and_says_when_none() {
        assert_eq!(describe(&[]), "  lock: none found");
        let d = describe(&["/a/m/state.lock.yaml".into(), "/b/m/state.lock.yaml".into()]);
        assert!(d.contains("/a/m/state.lock.yaml") && d.contains("/b/m/state.lock.yaml"));
    }

    fn lock_for(machine: &str) -> StateLock {
        let yaml = format!(
            "schema: \"1\"\nmachine: {machine}\nhostname: {machine}\ngenerated_at: \"2026-02-28T00:00:00Z\"\ngenerator: forjar\nblake3_version: \"1.8\"\nresources: {{}}\n"
        );
        serde_yaml_ng::from_str(&yaml).unwrap()
    }

    #[test]
    fn lock_paths_follow_the_state_dir_and_the_machine_name() {
        let two = [
            ("alpha".to_string(), lock_for("alpha")),
            ("beta".to_string(), lock_for("beta")),
        ];
        assert_eq!(
            resolved_lock_files(Path::new("/srv/media/state-a"), &two),
            [
                "/srv/media/state-a/alpha/state.lock.yaml",
                "/srv/media/state-a/beta/state.lock.yaml"
            ]
        );
        let one = [("gamma".to_string(), lock_for("gamma"))];
        assert_eq!(
            resolved_lock_files(Path::new("/srv/media/state-b"), &one),
            ["/srv/media/state-b/gamma/state.lock.yaml"]
        );
    }

    #[test]
    fn no_loaded_lock_gives_no_path() {
        assert!(resolved_lock_files(Path::new("/srv/media/state-a"), &[]).is_empty());
    }

    #[test]
    fn two_state_dirs_give_different_paths() {
        let a = absolute(PathBuf::from("/nonexistent-a/m/state.lock.yaml"));
        let b = absolute(PathBuf::from("/nonexistent-b/m/state.lock.yaml"));
        assert_ne!(
            describe(&[a.display().to_string()]),
            describe(&[b.display().to_string()])
        );
    }
}
