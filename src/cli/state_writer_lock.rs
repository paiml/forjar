//! #920: a command that rewrites state in place holds the locks of the state
//! dir from its first read to its last write. Without them it saves the copy it
//! read over what a running `apply` recorded meanwhile.

use super::commands::*;
use crate::core::error::ForjarError;
use crate::core::state::{hold_every_machine, ProcessLockGuard};
use std::path::{Path, PathBuf};

/// Takes the locks when `cmd` rewrites state; `None` for every other command.
/// `apply`, `destroy`, `undo`, `rollback` and `snapshot restore` take their own.
pub(super) fn hold_for(cmd: &Commands) -> Result<Option<ProcessLockGuard>, ForjarError> {
    let Some(dir) = writes_state_in(cmd) else {
        return Ok(None);
    };
    let makes_it = matches!(
        cmd,
        Commands::Lock(_) | Commands::LockMerge(_) | Commands::LockRebase(_)
    );
    if makes_it {
        std::fs::create_dir_all(&dir)
            .map_err(|e| ForjarError::other(format!("cannot create {}: {e}", dir.display())))?;
    } else if !dir.is_dir() {
        return Ok(None); // the command says itself what is not there
    }
    hold_every_machine(&dir).map(Some)
}

/// The state folder of one lock file: `<dir>/<machine>/state.lock.yaml`, or a
/// file directly in `<dir>`.
fn folder_of(file: &Path) -> Option<PathBuf> {
    let file = file.canonicalize().ok()?;
    let up = if file.ends_with("state.lock.yaml") {
        2
    } else {
        1
    };
    file.ancestors().nth(up).map(Path::to_path_buf)
}

/// The state dir that `cmd` rewrites. A preview (`--dry-run`, or no `--yes`
/// where one is asked for) writes nothing.
fn writes_state_in(cmd: &Commands) -> Option<PathBuf> {
    match cmd {
        Commands::Lock(a) if !(a.verify | a.dry_run) => {
            let workspace = a.workspace.as_deref();
            Some(super::workspace::resolve_state_dir(&a.state_dir, workspace))
        }
        Commands::Reseal(a) if !a.dry_run => resealed_in(a.file.as_deref(), &a.state_dir),
        _ => written_dir(cmd),
    }
}

/// `reseal` works on the state dir of the file that is named, else on `state_dir`.
fn resealed_in(file: Option<&Path>, state_dir: &Path) -> Option<PathBuf> {
    file.map_or(Some(state_dir.to_path_buf()), folder_of)
}

/// [`writes_state_in`] for a command that knows no `--dry-run`.
fn written_dir(cmd: &Commands) -> Option<PathBuf> {
    let dir = match cmd {
        Commands::LockPrune(LockPruneArgs { state_dir, yes, .. })
        | Commands::LockCompact(LockCompactArgs { state_dir, yes, .. })
        | Commands::LockGc(LockGcArgs { state_dir, yes, .. })
        | Commands::LockCompactAll(LockCompactAllArgs { state_dir, yes, .. })
            if *yes =>
        {
            state_dir
        }
        Commands::LockMerge(LockMergeArgs { output, .. })
        | Commands::LockRebase(LockRebaseArgs { output, .. }) => output,
        Commands::LockSign(LockSignArgs { state_dir, .. })
        | Commands::LockRotateKeys(LockRotateKeysArgs { state_dir, .. })
        | Commands::LockDefrag(LockDefragArgs { state_dir, .. })
        | Commands::LockNormalize(LockNormalizeArgs { state_dir, .. })
        | Commands::LockRepair(LockRepairArgs { state_dir, .. })
        | Commands::LockRehash(LockRehashArgs { state_dir, .. })
        | Commands::LockRestore(LockRestoreArgs { state_dir, .. })
        | Commands::LockTag(LockTagArgs { state_dir, .. })
        | Commands::LockMigrate(LockMigrateArgs { state_dir, .. })
        | Commands::StateMv(StateMvArgs { state_dir, .. })
        | Commands::StateRm(StateRmArgs { state_dir, .. })
        | Commands::StateEncrypt(StateEncryptArgs { state_dir, .. })
        | Commands::StateDecrypt(StateDecryptArgs { state_dir, .. })
        | Commands::StateRekey(StateRekeyArgs { state_dir, .. }) => state_dir,
        _ => return None,
    };
    Some(dir.clone())
}
