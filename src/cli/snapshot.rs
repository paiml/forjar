//! Snapshot management.

use crate::core::error::ForjarError;
use std::path::{Path, PathBuf};

/// State-dir subdirectories that belong to history/checkpoints rather than live
/// machine state and must be preserved across snapshot save/restore (#2517).
const PRESERVED_DIRS: &[&str] = &["generations", "snapshots", ".snapshots"];
const RESTORE_SKIP_DIRS: &[&str] = &[".snapshot.yaml", "generations", "snapshots", ".snapshots"];

/// Reject empty names, `.`, `..`, or any path containing separators/prefixes (#2517).
fn validate_snapshot_name(name: &str) -> Result<(), ForjarError> {
    let mut comps = Path::new(name).components();
    let is_single_normal = matches!(comps.next(), Some(std::path::Component::Normal(_)))
        && comps.next().is_none()
        && !name.contains('/')
        && !name.contains('\\');
    if !is_single_normal {
        return Err(ForjarError::other(format!(
            "invalid snapshot name '{name}'"
        )));
    }
    Ok(())
}

pub(crate) fn cmd_snapshot_save(name: &str, state_dir: &Path) -> Result<(), String> {
    snapshot_save_inner(name, state_dir).map_err(ForjarError::into_message)
}

fn snapshot_save_inner(name: &str, state_dir: &Path) -> Result<(), ForjarError> {
    validate_snapshot_name(name)?;
    if !is_real_dir(state_dir) {
        return Err(ForjarError::other(format!(
            "state directory does not exist: {}",
            state_dir.display()
        )));
    }
    let _locks = crate::core::state::hold_every_machine(state_dir)?;
    let _global =
        crate::core::state::hold_global_lock(state_dir).map_err(ForjarError::from_untyped)?;
    let snap_base = snapshots_dir(state_dir);
    if std::fs::symlink_metadata(&snap_base).is_ok() && !is_real_dir(&snap_base) {
        return Err(ForjarError::other(format!(
            "snapshots path is not a directory: {}",
            snap_base.display()
        )));
    }
    let snap_dir = snap_base.join(name);
    if std::fs::symlink_metadata(&snap_dir).is_ok() {
        return Err(ForjarError::other(format!(
            "snapshot '{name}' already exists"
        )));
    }
    std::fs::create_dir_all(&snap_dir)
        .map_err(|e| ForjarError::other(format!("cannot create snapshot dir: {e}")))?;
    if let Err(err) = write_snapshot_contents(name, state_dir, &snap_dir) {
        let _ = std::fs::remove_dir_all(&snap_dir);
        return Err(err);
    }
    println!("Snapshot saved: {name}");
    Ok(())
}

fn write_snapshot_contents(
    name: &str,
    state_dir: &Path,
    snap_dir: &Path,
) -> Result<(), ForjarError> {
    copy_dir_skip(state_dir, snap_dir, PRESERVED_DIRS)?;
    let meta = format!(
        "created_at: \"{}\"\nname: \"{}\"\n",
        crate::tripwire::eventlog::now_iso8601(),
        name
    );
    std::fs::write(snap_dir.join(".snapshot.yaml"), meta)
        .map_err(|e| ForjarError::other(format!("cannot write snapshot metadata: {e}")))
}

pub(crate) fn cmd_snapshot_list(state_dir: &Path, json: bool) -> Result<(), String> {
    let snap_base = snapshots_dir(state_dir);
    if !snap_base.exists() {
        if json {
            println!("[]");
        } else {
            println!("No snapshots.");
        }
        return Ok(());
    }

    let mut snapshots: Vec<(String, String)> = Vec::new();
    let entries =
        std::fs::read_dir(&snap_base).map_err(|e| format!("cannot read snapshots dir: {e}"))?;
    for entry in entries.flatten() {
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            let name = entry.file_name().to_string_lossy().to_string();
            let meta_path = entry.path().join(".snapshot.yaml");
            let created = if meta_path.exists() {
                std::fs::read_to_string(&meta_path)
                    .ok()
                    .and_then(|c| {
                        c.lines().find(|l| l.starts_with("created_at:")).map(|l| {
                            l.trim_start_matches("created_at:")
                                .trim()
                                .trim_matches('"')
                                .to_string()
                        })
                    })
                    .unwrap_or_else(|| "unknown".to_string())
            } else {
                "unknown".to_string()
            };
            snapshots.push((name, created));
        }
    }
    snapshots.sort_by(|a, b| a.0.cmp(&b.0));

    print_snapshot_list(&snapshots, json).map_err(|e| format!("JSON error: {e}"))
}

fn print_snapshot_list(snapshots: &[(String, String)], json: bool) -> serde_json::Result<()> {
    if json {
        let items: Vec<serde_json::Value> = snapshots
            .iter()
            .map(|(n, c)| serde_json::json!({"name": n, "created_at": c}))
            .collect();
        println!("{}", serde_json::to_string_pretty(&items)?);
    } else if snapshots.is_empty() {
        println!("No snapshots.");
    } else {
        for (name, created) in snapshots {
            println!("  {name} ({created})");
        }
    }
    Ok(())
}

pub(crate) fn cmd_snapshot_restore(name: &str, state_dir: &Path, yes: bool) -> Result<(), String> {
    snapshot_restore_hook(name, state_dir, yes, || {}).map_err(ForjarError::into_message)
}

/// True when `p` is a real directory (not a symlink to a directory).
pub(crate) fn is_real_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_dir())
}

/// True when `p` is a real regular file (not a symlink).
pub(crate) fn is_real_file(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file())
}

fn verify_snapshot_dir(state_dir: &Path, name: &str) -> Result<PathBuf, ForjarError> {
    let snap_base = snapshots_dir(state_dir);
    let snap_dir = snap_base.join(name);
    if !is_real_dir(&snap_base) || !is_real_dir(&snap_dir) {
        return Err(ForjarError::other(format!(
            "snapshot '{name}' does not exist"
        )));
    }
    Ok(snap_dir)
}

/// Recursively verify every non-skipped subdir and regular file under `root`
/// is readable without following symlinks (#2517).
pub(crate) fn verify_dir_readable(root: &Path, skip: &[&str]) -> Result<(), ForjarError> {
    let entries = std::fs::read_dir(root)
        .map_err(|e| ForjarError::other(format!("cannot read {}: {e}", root.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| {
            ForjarError::other(format!("cannot read entry in {}: {e}", root.display()))
        })?;
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if skip.contains(&text.as_ref()) || crate::core::state::is_lock_file(&text) {
            continue;
        }
        verify_entry_readable(&entry)?;
    }
    Ok(())
}

fn verify_entry_readable(entry: &std::fs::DirEntry) -> Result<(), ForjarError> {
    let path = entry.path();
    let ft = entry
        .file_type()
        .map_err(|e| ForjarError::other(format!("cannot inspect {}: {e}", path.display())))?;
    if ft.is_dir() {
        verify_dir_readable(&path, &[])
    } else if ft.is_file() {
        std::fs::File::open(&path)
            .map(|_| ())
            .map_err(|e| ForjarError::other(format!("cannot read {}: {e}", path.display())))
    } else {
        Ok(())
    }
}

/// Core snapshot restore with a post-lock hook for deterministic TOCTOU tests.
pub(super) fn snapshot_restore_hook(
    name: &str,
    state_dir: &Path,
    yes: bool,
    after_locks: impl FnOnce(),
) -> Result<(), ForjarError> {
    validate_snapshot_name(name)?;
    let _pre = verify_snapshot_dir(state_dir, name)?;
    if !yes {
        return Err(ForjarError::other(
            "Restore will overwrite current state. Use --yes to confirm.",
        ));
    }

    // #920: an `apply` that runs now would write into the state this replaces.
    let _locks = crate::core::state::hold_every_machine(state_dir)?;
    let _global =
        crate::core::state::hold_global_lock(state_dir).map_err(ForjarError::from_untyped)?;
    after_locks();
    // #2517: re-check existence and readability under the locks so a snapshot
    // deleted or made unreadable while waiting never wipes live state.
    let snap_dir = verify_snapshot_dir(state_dir, name)?;
    verify_dir_readable(&snap_dir, RESTORE_SKIP_DIRS)?;
    clear_state_dir(state_dir, PRESERVED_DIRS)?;

    // Copy snapshot back (excluding metadata, preserved dirs, and lock files)
    copy_dir_skip(&snap_dir, state_dir, RESTORE_SKIP_DIRS)?;

    println!("Restored snapshot: {name}");
    Ok(())
}

/// Empties a state dir before a restore, except for `keep` and the lock files:
/// removing a held lock would let a second forjar in (#920).
pub(crate) fn clear_state_dir(state_dir: &Path, keep: &[&str]) -> Result<(), ForjarError> {
    let entries = match std::fs::read_dir(state_dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        entries => {
            entries.map_err(|e| ForjarError::other(format!("cannot read state dir: {e}")))?
        }
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if keep.contains(&name.as_str()) || crate::core::state::is_lock_file(&name) {
            continue;
        }
        clear_entry(&entry)?;
    }
    Ok(())
}

/// Removes one entry of a state dir, a folder with all but its lock files.
fn clear_entry(entry: &std::fs::DirEntry) -> Result<(), ForjarError> {
    use std::io::ErrorKind::{DirectoryNotEmpty, NotFound};
    let path = entry.path();
    let removed = if entry.file_type().is_ok_and(|t| t.is_dir()) {
        clear_state_dir(&path, &[])?;
        std::fs::remove_dir(&path)
    } else {
        std::fs::remove_file(&path)
    };
    match removed {
        // A lock is left in it, or another forjar stepped back and tidied up.
        Err(e) if matches!(e.kind(), DirectoryNotEmpty | NotFound) => Ok(()),
        other => {
            other.map_err(|e| ForjarError::other(format!("cannot remove {}: {e}", path.display())))
        }
    }
}

pub(crate) fn cmd_snapshot_delete(name: &str, state_dir: &Path) -> Result<(), String> {
    validate_snapshot_name(name).map_err(ForjarError::into_message)?;
    verify_snapshot_dir(state_dir, name).map_err(ForjarError::into_message)?;
    let _global = crate::core::state::hold_global_lock(state_dir)?;
    let snap_dir = verify_snapshot_dir(state_dir, name).map_err(ForjarError::into_message)?;
    std::fs::remove_dir_all(&snap_dir).map_err(|e| format!("cannot delete snapshot: {e}"))?;
    println!("Deleted snapshot: {name}");
    Ok(())
}

// FJ-260: forjar snapshot — named state checkpoints

pub(crate) fn snapshots_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("snapshots")
}

/// Recursively copy a directory, skipping entries whose name matches `skip`.
pub(crate) fn copy_dir_recursive(src: &Path, dst: &Path, skip: &str) -> Result<(), String> {
    let list: &[&str] = if skip.is_empty() { &[] } else { &[skip] };
    copy_dir_skip(src, dst, list).map_err(ForjarError::into_message)
}

/// Recursively copy a directory, skipping entries in `skip`, symlinks, and lock files.
fn copy_dir_skip(src: &Path, dst: &Path, skip: &[&str]) -> Result<(), ForjarError> {
    let entries = std::fs::read_dir(src)
        .map_err(|e| ForjarError::other(format!("cannot read {}: {e}", src.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| {
            ForjarError::other(format!("cannot read entry in {}: {e}", src.display()))
        })?;
        let name = entry.file_name();
        let text = name.to_string_lossy();
        if skip.contains(&text.as_ref()) || crate::core::state::is_lock_file(&text) {
            continue;
        }
        copy_dir_entry(&entry, &dst.join(&name))?;
    }
    Ok(())
}

/// Copy one directory entry recursively without following symlinks.
fn copy_dir_entry(entry: &std::fs::DirEntry, dst_path: &Path) -> Result<(), ForjarError> {
    let src_path = entry.path();
    let ft = entry
        .file_type()
        .map_err(|e| ForjarError::other(format!("cannot inspect {}: {e}", src_path.display())))?;
    if ft.is_dir() {
        std::fs::create_dir_all(dst_path).map_err(|e| {
            ForjarError::other(format!("cannot create {}: {e}", dst_path.display()))
        })?;
        copy_dir_skip(&src_path, dst_path, &[])
    } else if ft.is_file() {
        std::fs::copy(&src_path, dst_path).map_err(|e| {
            ForjarError::other(format!(
                "cannot copy {} → {}: {e}",
                src_path.display(),
                dst_path.display()
            ))
        })?;
        Ok(())
    } else {
        Ok(())
    }
}
