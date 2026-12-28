//! Shared CLI helpers: color re-exports, parsing, state utilities.

use crate::core::{parser, types};
use std::path::Path;

// Re-export color system from colors.rs for backward compatibility.
// All callers that `use super::helpers::*` continue to work unchanged.
#[allow(unused_imports)]
pub(crate) use super::colors::{bold, color_enabled, dim, green, red, yellow, NO_COLOR};

/// Parse, validate, and expand recipes in a forjar config file.
pub(crate) fn parse_and_validate(file: &Path) -> Result<types::ForjarConfig, String> {
    parser::parse_and_validate(file)
}

/// Refuse to report on a state directory that is not there.
///
/// [`discover_machines`] swallows the read error and answers "no machines", so
/// every command built on it used to treat a wrong `--state-dir`, a wiped
/// state, or a run before the first apply as an empty-but-healthy state and
/// exit 0 — `lock-validate` printing "All 0 lock files are valid" at a path
/// that does not exist. `lock-verify` and `lock-info` always rejected it; this
/// is that check, shared, so the rest can match them.
pub(crate) fn require_state_dir(state_dir: &Path) -> Result<(), String> {
    if state_dir.exists() {
        Ok(())
    } else {
        Err(format!(
            "state directory not found: {}",
            state_dir.display()
        ))
    }
}

/// FJ-1270 / CB-2010: BLAKE3 sidecar verification failures for a state directory,
/// as `(machine, reason)` pairs. Empty means every lock file still hashes to the
/// `.b3` sidecar written beside it by `save_lock`.
///
/// This is the measurement the `lock-verify` / `lock-integrity` / `lock-validate` /
/// `lock-audit` commands exist to make. Every one of them used to skip it and print
/// a green result from the lock's own self-reported hash *fields* — which a tamperer
/// controls — so a rewritten body, a deleted sidecar and a deleted lock all passed.
///
/// Unlike [`crate::core::state::integrity::has_errors`] (used by `apply`, which
/// tolerates a missing sidecar so pre-FJ-1270 state dirs still converge), this
/// counts a missing sidecar as a failure: a command whose whole job is integrity has
/// no instrument without it, and an absent verifier is a NO-GO, never a pass.
pub(crate) fn sidecar_failures(state_dir: &Path) -> Vec<(String, String)> {
    use crate::core::state::integrity;
    integrity::verify_state_integrity(state_dir)
        .iter()
        .filter_map(|r| {
            let reason = integrity::failure_reason(r)?;
            Some((sidecar_machine_name(state_dir, r), reason))
        })
        .collect()
}

/// Machine a sidecar result belongs to — the lock's parent directory name, or
/// `<global>` for `state_dir/forjar.lock.yaml`.
fn sidecar_machine_name(
    state_dir: &Path,
    result: &crate::core::state::integrity::IntegrityResult,
) -> String {
    crate::core::state::integrity::result_path(result)
        .and_then(|p| p.parent())
        .filter(|parent| *parent != state_dir)
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "<global>".to_string())
}

/// Discover machine names from a state directory by listing subdirectories that contain state.lock.yaml.
pub(crate) fn discover_machines(state_dir: &Path) -> Vec<String> {
    let mut machines = Vec::new();
    if let Ok(entries) = std::fs::read_dir(state_dir) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                let name = entry.file_name().to_string_lossy().to_string();
                if entry.path().join("state.lock.yaml").exists() {
                    machines.push(name);
                }
            }
        }
    }
    machines.sort();
    machines
}

/// The machines of a state dir, or only `machine` where one is asked for.
pub(crate) fn asked_machines(state_dir: &Path, machine: Option<&str>) -> Vec<String> {
    let mut machines = discover_machines(state_dir);
    machines.retain(|m| machine.is_none_or(|asked| m == asked));
    machines
}

/// The lock of `machine`; `None` when there is none that can be read.
pub(crate) fn read_lock(state_dir: &Path, machine: &str) -> Option<types::StateLock> {
    let path = state_dir.join(machine).join("state.lock.yaml");
    serde_yaml_ng::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

#[cfg(test)]
mod tests_sidecar_machine_name {
    use super::*;
    use crate::core::state::integrity::IntegrityResult;
    use std::path::PathBuf;

    const STATE: &str = "/srv/media/state";

    #[test]
    fn a_lock_that_cannot_be_read_is_none() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("bad")).unwrap();
        std::fs::write(dir.path().join("bad/state.lock.yaml"), "[").unwrap();
        assert_eq!(asked_machines(dir.path(), Some("bad")), ["bad"]);
        assert!(asked_machines(dir.path(), Some("no")).is_empty());
        assert!(read_lock(dir.path(), "bad").is_none() && read_lock(dir.path(), "no").is_none());
    }

    #[test]
    fn lock_in_a_machine_directory_is_named_by_that_directory() {
        let web =
            IntegrityResult::MissingSidecar(PathBuf::from("/srv/media/state/web1/state.lock.yaml"));
        assert_eq!(sidecar_machine_name(Path::new(STATE), &web), "web1");
        let db = IntegrityResult::HashMismatch {
            file: PathBuf::from("/srv/media/state/db-2/state.lock.yaml"),
            expected: "aa".to_string(),
            actual: "bb".to_string(),
        };
        assert_eq!(sidecar_machine_name(Path::new(STATE), &db), "db-2");
    }

    #[test]
    fn lock_two_directories_below_the_root_is_named_by_its_immediate_parent() {
        let nested = IntegrityResult::InvalidYaml(
            PathBuf::from("/srv/media/state/a/db-2/state.lock.yaml"),
            "bad".to_string(),
        );
        assert_eq!(sidecar_machine_name(Path::new(STATE), &nested), "db-2");
        let deeper =
            IntegrityResult::MissingLock(PathBuf::from("/srv/media/state/a/b/c/state.lock.yaml"));
        assert_eq!(sidecar_machine_name(Path::new(STATE), &deeper), "c");
    }

    #[test]
    fn lock_directly_in_the_state_root_and_ok_results_are_global() {
        let root = IntegrityResult::MissingLock(PathBuf::from("/srv/media/state/forjar.lock.yaml"));
        assert_eq!(sidecar_machine_name(Path::new(STATE), &root), "<global>");
        let root_sidecar =
            IntegrityResult::MissingSidecar(PathBuf::from("/srv/media/state/forjar.lock.yaml"));
        assert_eq!(
            sidecar_machine_name(Path::new(STATE), &root_sidecar),
            "<global>"
        );
        assert_eq!(
            sidecar_machine_name(Path::new(STATE), &IntegrityResult::Ok),
            "<global>"
        );
    }
}
