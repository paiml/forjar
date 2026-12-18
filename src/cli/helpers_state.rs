//! State loading and machine discovery helpers.

use crate::core::{state, types};
use std::path::Path;

/// Load lock files for machines referenced in the config.
pub(crate) fn load_machine_locks(
    config: &types::ForjarConfig,
    state_dir: &Path,
    machine_filter: Option<&str>,
) -> Result<std::collections::HashMap<String, types::StateLock>, String> {
    let mut locks = std::collections::HashMap::new();
    if !state_dir.exists() {
        return Ok(locks);
    }
    for machine_name in config.machines.keys() {
        if let Some(filter) = machine_filter {
            if machine_name != filter {
                continue;
            }
        }
        if let Some(lock) = state::load_lock(state_dir, machine_name)? {
            locks.insert(machine_name.clone(), lock);
        }
    }
    Ok(locks)
}

/// List machine names from state directory subdirectories.
pub(crate) fn list_state_machines(state_dir: &Path) -> Result<Vec<String>, String> {
    let mut machines = Vec::new();
    let entries =
        std::fs::read_dir(state_dir).map_err(|e| format!("cannot read state dir: {e}"))?;
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            let name = entry.file_name().to_string_lossy().to_string();
            // Skip hidden dirs and non-machine dirs
            if !name.starts_with('.') {
                machines.push(name);
            }
        }
    }
    machines.sort();
    Ok(machines)
}

// ============================================================================
// FJ-212: state-mv — rename a resource in state
// ============================================================================

/// Load all machine locks for planning (used by watch).
pub(crate) fn load_all_locks(
    state_dir: &Path,
    config: &types::ForjarConfig,
) -> std::collections::HashMap<String, types::StateLock> {
    let mut locks = std::collections::HashMap::new();
    for machine_name in config.machines.keys() {
        if let Ok(Some(lock)) = state::load_lock(state_dir, machine_name) {
            locks.insert(machine_name.clone(), lock);
        }
    }
    // Also check for "localhost" resources
    if config
        .resources
        .values()
        .any(|r| matches!(&r.machine, types::MachineTarget::Single(m) if m == "local" || m == "localhost"))
    {
        if let Ok(Some(lock)) = state::load_lock(state_dir, "local") {
            locks.insert("local".to_string(), lock);
        }
    }
    locks
}

#[allow(clippy::too_many_arguments)]
/// FJ-285: Collect a resource and its transitive dependencies.
pub(crate) fn collect_transitive_deps(
    config: &types::ForjarConfig,
    target: &str,
) -> Result<std::collections::HashSet<String>, String> {
    if !config.resources.contains_key(target) {
        return Err(format!("resource '{target}' not found"));
    }
    let mut visited = std::collections::HashSet::new();
    let mut stack = vec![target.to_string()];
    while let Some(id) = stack.pop() {
        if !visited.insert(id.clone()) {
            continue;
        }
        if let Some(r) = config.resources.get(&id) {
            for dep in &r.depends_on {
                stack.push(dep.clone());
            }
        }
    }
    Ok(visited)
}

/// Glob matching for resource ids: `*` matches any run of characters anywhere
/// in the pattern, and `{a,b}` matches either alternative (nested and repeated
/// groups expand as their cartesian product). An unbalanced brace is literal.
///
/// forjar#622: this used to honour a `*` only at the start and/or end, so
/// `a*a` and `{a,b}-dir` were exact-match literals that matched nothing — and a
/// selector that matches nothing silently selects the wrong set.
pub(crate) fn simple_glob_match(pattern: &str, text: &str) -> bool {
    expand_braces(pattern)
        .iter()
        .any(|alt| star_match(alt.as_bytes(), text.as_bytes()))
}

/// `a{b,c}d{e,f}` → `abde abdf acde acdf`. No balanced group → the pattern.
fn expand_braces(pattern: &str) -> Vec<String> {
    let Some((open, close)) = first_brace_group(pattern) else {
        return vec![pattern.to_string()];
    };
    let (head, body, tail) = (
        &pattern[..open],
        &pattern[open + 1..close],
        &pattern[close + 1..],
    );
    split_top_level(body)
        .into_iter()
        .flat_map(|alt| expand_braces(&format!("{head}{alt}{tail}")))
        .collect()
}

/// Byte offsets of the first `{` that has a matching `}`.
fn first_brace_group(pattern: &str) -> Option<(usize, usize)> {
    let bytes = pattern.as_bytes();
    (0..bytes.len())
        .filter(|&i| bytes[i] == b'{')
        .find_map(|open| matching_close(bytes, open).map(|close| (open, close)))
}

/// Offset of the `}` that closes the `{` at `open`, if there is one.
fn matching_close(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, b) in bytes.iter().enumerate().skip(open) {
        depth = nest_depth(depth, *b);
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

/// The brace depth after reading `b`.
fn nest_depth(depth: usize, b: u8) -> usize {
    match b {
        b'{' => depth + 1,
        b'}' => depth.saturating_sub(1),
        _ => depth,
    }
}

/// Split a brace body on the commas that are not inside a nested group.
fn split_top_level(body: &str) -> Vec<&str> {
    let (mut parts, mut depth, mut start) = (Vec::new(), 0usize, 0usize);
    for (i, b) in body.bytes().enumerate() {
        if b == b',' && depth == 0 {
            parts.push(&body[start..i]);
            start = i + 1;
        }
        depth = nest_depth(depth, b);
    }
    parts.push(&body[start..]);
    parts
}

/// `*`-only wildcard match with single-star backtracking (linear in practice).
fn star_match(p: &[u8], t: &[u8]) -> bool {
    let (mut pi, mut ti) = (0, 0);
    let mut resume: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && p[pi] == b'*' {
            resume = Some((pi, ti));
            pi += 1;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some((sp, st)) = resume {
            pi = sp + 1;
            ti = st + 1;
            resume = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&b| b == b'*')
}
/// Load lock files from a generation directory, optionally filtered by machine.
pub(super) fn load_generation_locks(
    gen_dir: &std::path::Path,
    machine_filter: Option<&str>,
) -> std::collections::HashMap<String, crate::core::types::StateLock> {
    let mut locks = std::collections::HashMap::new();
    let Ok(entries) = std::fs::read_dir(gen_dir) else {
        return locks;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if let Some(filter) = machine_filter {
            if name != filter {
                continue;
            }
        }
        let lock_path = state::lock_file_path(gen_dir, &name);
        if let Ok(content) = std::fs::read_to_string(&lock_path) {
            if let Ok(lock) = serde_yaml_ng::from_str::<crate::core::types::StateLock>(&content) {
                locks.insert(name, lock);
            }
        }
    }
    locks
}

/// forjar#1590: the strict reading of a target generation, for undo. A machine
/// with no lock file held nothing, so it is skipped. A lock that exists but
/// cannot be read or parsed is an error naming the machine: skipping it would
/// read as "this machine holds nothing", and undo would then destroy resources
/// the target still declares. Refuse before any prune runs.
pub(super) fn load_generation_locks_strict(
    gen_dir: &std::path::Path,
    machine_filter: Option<&str>,
) -> Result<std::collections::HashMap<String, crate::core::types::StateLock>, String> {
    let mut locks = std::collections::HashMap::new();
    // A missing generation directory holds nothing; one that exists but cannot
    // be read is refused, because an empty read would destroy what it declares.
    let entries = match std::fs::read_dir(gen_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(locks),
        Err(e) => {
            return Err(format!(
                "cannot read the target generation '{}': {e}",
                gen_dir.display()
            ))
        }
    };
    for entry in entries {
        let entry = entry.map_err(|e| {
            format!(
                "cannot read an entry of the target generation '{}': {e}",
                gen_dir.display()
            )
        })?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || machine_filter.is_some_and(|f| name != f) {
            continue;
        }
        if let Some(lock) = strict_machine_lock(gen_dir, &entry, &name)? {
            locks.insert(name, lock);
        }
    }
    Ok(locks)
}

/// One entry of a generation directory. Machines are directories; plain files
/// copied from the state root (forjar.lock.yaml, destroy-log.jsonl) and
/// symlinks are not machines and yield `None`, as does a machine with no lock.
/// The path comes from the state module (`lock_file_path`), so this file does
/// not spell the lock file name. Only NotFound means "no lock": every other
/// read failure is refused, and `load_lock` is not used because its `exists()`
/// test reads any failed stat as "no lock".
fn strict_machine_lock(
    gen_dir: &std::path::Path,
    entry: &std::fs::DirEntry,
    name: &str,
) -> Result<Option<crate::core::types::StateLock>, String> {
    let file_type = entry.file_type().map_err(|e| {
        format!("cannot read the type of the target generation's entry '{name}': {e}")
    })?;
    if !file_type.is_dir() {
        return Ok(None);
    }
    let lock_path = crate::core::state::lock_file_path(gen_dir, name);
    let content = match std::fs::read_to_string(&lock_path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "cannot read the target generation's lock for '{name}': {e}"
            ))
        }
    };
    serde_yaml_ng::from_str::<crate::core::types::StateLock>(&content)
        .map(Some)
        .map_err(|e| format!("cannot parse the target generation's lock for '{name}': {e}"))
}

/// FJ-1388: Get the current generation number before apply starts.
pub(super) fn pre_apply_generation(state_dir: &std::path::Path) -> Option<u32> {
    let gen_dir = state_dir.join("generations");
    super::generation::current_generation(&gen_dir)
}

/// FJ-1388: Rollback to pre-apply generation on failure.
///
/// PMAT-174: the multi-stack refusal (PMAT-162) leaves here as an `Err`, not as
/// `warning: generation rollback failed`. A rollback in a dir several stacks
/// share is whole-dir, so it would revert the neighbours; that is a refusal the
/// run must exit on, and it used to be one line of stderr under a failed apply
/// that exited on the resources instead.
///
/// `apply` no longer reaches it — `apply_preflight::rollback_on_failure_gate`
/// asks the same question before the first byte is written, which is where an
/// operator can still act on the answer. This copy stays because it is what any
/// future caller of the rollback path inherits, and because a guard that only
/// exists at the entrance is one refactor away from being missed.
///
/// Every OTHER rollback failure keeps its warning: the run is already failing
/// on its resources, and a missing generation dir is not a reason to replace
/// that diagnosis with a different one.
pub(super) fn maybe_rollback_generation(
    rollback_on_failure: bool,
    state_dir: &std::path::Path,
    pre_apply_gen: Option<u32>,
    verbose: bool,
) -> Result<(), String> {
    if !rollback_on_failure {
        return Ok(());
    }
    let Some(gen) = pre_apply_gen else {
        return Ok(());
    };
    super::generation::restore::refuse_multi_stack_restore(state_dir, Some(gen))?;
    eprintln!("rollback: restoring state to generation {gen}");
    if let Err(e) = super::generation::rollback_to_generation(state_dir, gen, true) {
        eprintln!("warning: generation rollback failed: {e}");
    } else if verbose {
        eprintln!("rollback: restored to generation {gen}");
    }
    Ok(())
}

#[cfg(test)]
mod strict_reader_tests {
    use super::load_generation_locks_strict;

    #[test]
    fn a_machine_with_no_lock_holds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("web")).unwrap();
        let locks = load_generation_locks_strict(dir.path(), None).unwrap();
        assert!(locks.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_lock_that_exists_but_cannot_be_read_is_refused_not_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let machine = dir.path().join("web");
        std::fs::create_dir(&machine).unwrap();
        // A link that points at itself: stat fails (ELOOP), so an exists() test
        // reports "no lock", while a read reports an error that is not NotFound.
        let lock = machine.join("state.lock.yaml");
        std::os::unix::fs::symlink(&lock, &lock).unwrap();
        assert!(load_generation_locks_strict(dir.path(), None).is_err());
    }
}

#[cfg(test)]
mod split_top_level_tests {
    use super::split_top_level;

    #[test]
    fn splits_on_top_level_commas_in_order() {
        assert_eq!(split_top_level("a,{b,c},d"), vec!["a", "{b,c}", "d"]);
    }

    #[test]
    fn keeps_commas_inside_nested_groups() {
        assert_eq!(split_top_level("{a,{b,c}},d"), vec!["{a,{b,c}}", "d"]);
    }

    #[test]
    fn keeps_empty_alternatives() {
        assert_eq!(split_top_level("a,,b"), vec!["a", "", "b"]);
    }

    #[test]
    fn body_without_commas_is_one_part() {
        assert_eq!(split_top_level("abc"), vec!["abc"]);
    }
}
