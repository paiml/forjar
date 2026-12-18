//! forjar#661: which machines, and whose entries, `lock-prune -f <config>` may touch.
//!
//! `lock-prune` used to walk every machine directory under `--state-dir` and call
//! every lock key the ONE `-f` config lacks "stale". In a state dir shared by two
//! stacks that deletes the other stack's entries, and on a machine the config
//! never declared. Lock entries do not record their stack (that is #561), so the
//! guard here is the one the stamps allow: only machines the config declares, and
//! never a machine another stack's stamp also lists.

use crate::core::types;
use std::path::Path;

/// Machine directories under `state_dir` that `config` declares, sorted.
pub(super) fn declared_machine_dirs(
    config: &types::ForjarConfig,
    state_dir: &Path,
) -> Result<Vec<String>, String> {
    let entries =
        std::fs::read_dir(state_dir).map_err(|e| format!("cannot read state dir: {e}"))?;
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| config.machines.contains_key(n))
        .collect();
    names.sort();
    Ok(names)
}

/// The other stack that owns `machine` per the global lock's stamps, if any.
fn other_owner(
    global: Option<&types::GlobalLock>,
    own_stack: &str,
    machine: &str,
) -> Option<String> {
    global?
        .stacks
        .iter()
        .find(|(name, stamp)| {
            name.as_str() != own_stack && stamp.machines.iter().any(|m| m == machine)
        })
        .map(|(name, _)| name.clone())
}

/// Refuse to prune `stale` entries from a machine that another stack also owns.
pub(super) fn refuse_if_owned_by_other(
    global: Option<&types::GlobalLock>,
    own_stack: &str,
    machine: &str,
    stale: &[String],
) -> Result<(), String> {
    if stale.is_empty() {
        return Ok(());
    }
    match other_owner(global, own_stack, machine) {
        None => Ok(()),
        Some(other) => Err(format!(
            "refusing to prune machine '{machine}': stack '{other}' also owns it in this state dir, \
             and lock entries do not record their stack, so {} (not in stack '{own_stack}') may be \
             '{other}''s. Give each stack its own --state-dir (#561 will key locks by machine and stack).",
            stale
                .iter()
                .map(|s| format!("'{s}'"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::state::stamp::StackStamp;

    /// A global lock in which each named stack owns the listed machines.
    fn lock_with(owners: &[(&str, &[&str])]) -> types::GlobalLock {
        let mut lock = crate::core::state::new_global_lock("cfg");
        for (stack, machines) in owners {
            lock.stacks.insert(
                (*stack).to_string(),
                StackStamp {
                    file: None,
                    last_apply: "t".to_string(),
                    generator: "g".to_string(),
                    machines: machines.iter().map(|m| m.to_string()).collect(),
                    outputs: Vec::new(),
                },
            );
        }
        lock
    }

    #[test]
    fn no_stale_entries_means_nothing_to_refuse() {
        let lock = lock_with(&[("other", &["m1"])]);
        assert!(refuse_if_owned_by_other(Some(&lock), "mine", "m1", &[]).is_ok());
    }

    #[test]
    fn no_global_lock_or_no_other_owner_allows_the_prune() {
        let stale = vec!["k1".to_string()];
        assert!(refuse_if_owned_by_other(None, "mine", "m1", &stale).is_ok());
        let own_only = lock_with(&[("mine", &["m1"]), ("other", &["m2"])]);
        assert!(refuse_if_owned_by_other(Some(&own_only), "mine", "m1", &stale).is_ok());
    }

    #[test]
    fn another_stack_owning_the_machine_refuses_and_names_it() {
        let lock = lock_with(&[("mine", &["m1"]), ("other", &["m1"])]);
        let stale = vec!["k1".to_string(), "k2".to_string()];
        let err = refuse_if_owned_by_other(Some(&lock), "mine", "m1", &stale).unwrap_err();
        assert!(err.contains("refusing to prune machine 'm1'"));
        assert!(err.contains("stack 'other' also owns it"));
        assert!(err.contains("'k1', 'k2'"));
    }
}
