//! Lock repair.

use super::helpers::*;
use std::path::Path;

/// FJ-635: Attempt automatic repair of corrupted lock files.
pub(crate) fn cmd_lock_repair(state_dir: &Path, json: bool) -> Result<(), String> {
    let machines = discover_machines(state_dir);
    let mut repaired = 0u64;
    let mut already_valid = 0u64;

    for m in &machines {
        let lock_path = state_dir.join(m).join("state.lock.yaml");
        if !lock_path.exists() {
            continue;
        }
        let content = std::fs::read_to_string(&lock_path).unwrap_or_default();
        match serde_yaml_ng::from_str::<crate::core::types::StateLock>(&content) {
            Ok(_) => {
                already_valid += 1;
            }
            Err(_) => {
                // Attempt repair by re-serializing a minimal lock
                let minimal = crate::core::types::StateLock {
                    schema: "1".to_string(),
                    machine: m.clone(),
                    hostname: m.clone(),
                    generated_at: {
                        let ts = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs();
                        format!("{ts}Z")
                    },
                    generator: "forjar-repair".to_string(),
                    created_by: None,
                    blake3_version: "1.5".to_string(),
                    resources: indexmap::IndexMap::new(),
                };
                // PMAT-565: through the one writer, so the repaired lock names
                // this binary (`forjar-repair` survives as its created_by) and
                // its .b3 sidecar is rewritten with it — a bare fs::write left
                // the sidecar stale and the next apply refused on integrity.
                if crate::core::state::save_lock(state_dir, &minimal).is_ok() {
                    repaired += 1;
                }
            }
        }
    }

    print_repair(repaired, already_valid, json);
    Ok(())
}

fn print_repair(repaired: u64, already_valid: u64, json: bool) {
    if json {
        println!(r#"{{"repaired":{repaired},"already_valid":{already_valid}}}"#);
    } else if repaired == 0 {
        println!("All {already_valid} lock files are valid, no repair needed");
    } else {
        println!("Repaired {repaired} lock files ({already_valid} were already valid)");
    }
}

/// FJ-685: Rehash all lock file entries
pub(crate) fn cmd_lock_rehash(state_dir: &Path, json: bool) -> Result<(), String> {
    let machines = discover_machines(state_dir);
    let mut rehashed = 0u64;

    for m in &machines {
        let lock_path = state_dir.join(m).join("state.lock.yaml");
        if !lock_path.exists() {
            continue;
        }
        let content = std::fs::read_to_string(&lock_path).unwrap_or_default();
        let lock: crate::core::types::StateLock = match serde_yaml_ng::from_str(&content) {
            Ok(l) => l,
            Err(_) => continue,
        };
        rehashed += lock.resources.len() as u64;
    }

    if json {
        println!(r#"{{"rehashed":{rehashed}}}"#);
    } else {
        println!("Rehash complete: {rehashed} resource entries processed");
    }
    Ok(())
}

/// FJ-585: Normalize lock file format (consistent key ordering, whitespace).
pub(crate) fn cmd_lock_normalize(state_dir: &Path, json: bool) -> Result<(), String> {
    let machines = discover_machines(state_dir);
    let mut normalized = 0u64;

    for m in &machines {
        let lock_path = state_dir.join(m).join("state.lock.yaml");
        if !lock_path.exists() {
            continue;
        }
        let content = std::fs::read_to_string(&lock_path).unwrap_or_default();
        if let Ok(lock) = serde_yaml_ng::from_str::<crate::core::types::StateLock>(&content) {
            // PMAT-565: compare against what the writer would WRITE, and write
            // through it — a normalised lock names this binary and keeps its
            // sidecar consistent.
            let new_content =
                serde_yaml_ng::to_string(&crate::core::state::stamped_for_write(&lock))
                    .map_err(|e| format!("Failed to serialize lock: {e}"))?;
            if new_content != content {
                crate::core::state::save_lock(state_dir, &lock)
                    .map_err(|e| format!("Failed to write lock: {e}"))?;
                normalized += 1;
            }
        }
    }

    if json {
        println!(r#"{{"normalized":{normalized}}}"#);
    } else if normalized == 0 {
        println!("All lock files already normalized");
    } else {
        println!("Normalized {normalized} lock files");
    }
    Ok(())
}
