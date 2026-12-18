//! FJ-1304: Reference scanning for store paths.
//!
//! Scans store entry output files for BLAKE3 store path hashes, building
//! the reference graph needed by garbage collection (Section 7).
//!
//! References are discovered by conservative scanning — any 64-char hex
//! string prefixed by `blake3:` that matches a known store hash is
//! recorded as a reference.

use std::collections::BTreeSet;
use std::path::Path;

/// Pattern length for a BLAKE3 store hash: "blake3:" (7) + 64 hex = 71 chars.
const BLAKE3_PREFIX: &str = "blake3:";
const HEX_HASH_LEN: usize = 64;

/// Scan a single file's contents for store hash references.
///
/// Returns the set of `blake3:<hex>` strings found in the file content
/// that also appear in `known_hashes`.
pub fn scan_file_refs(content: &[u8], known_hashes: &BTreeSet<String>) -> BTreeSet<String> {
    let text = String::from_utf8_lossy(content);
    let mut refs = BTreeSet::new();

    for (idx, _) in text.match_indices(BLAKE3_PREFIX) {
        let end = idx + BLAKE3_PREFIX.len() + HEX_HASH_LEN;
        if end <= text.len() {
            let candidate = &text[idx..end];
            if is_valid_blake3_hash(candidate) && known_hashes.contains(candidate) {
                refs.insert(candidate.to_string());
            }
        }
    }
    refs
}

/// Scan all files in a directory tree for store hash references.
///
/// Returns the union of references found across all files.
pub fn scan_directory_refs(
    dir: &Path,
    known_hashes: &BTreeSet<String>,
) -> Result<BTreeSet<String>, String> {
    let mut all_refs = BTreeSet::new();
    scan_dir_recursive(dir, known_hashes, &mut all_refs)?;
    Ok(all_refs)
}

/// Check whether a string matches `blake3:<64 hex chars>`.
pub fn is_valid_blake3_hash(s: &str) -> bool {
    if let Some(hex) = s.strip_prefix(BLAKE3_PREFIX) {
        hex.len() == HEX_HASH_LEN && hex.chars().all(|c| c.is_ascii_hexdigit())
    } else {
        false
    }
}

fn scan_dir_recursive(
    dir: &Path,
    known_hashes: &BTreeSet<String>,
    refs: &mut BTreeSet<String>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("read dir {}: {e}", dir.display()))?;
    let mut children: Vec<std::fs::DirEntry> = entries.filter_map(|e| e.ok()).collect();
    children.sort_by_key(|e| e.file_name());

    for entry in children {
        let ft = entry.file_type().map_err(|e| format!("stat: {e}"))?;
        let path = entry.path();
        if ft.is_file() {
            if let Ok(content) = std::fs::read(&path) {
                let file_refs = scan_file_refs(&content, known_hashes);
                refs.extend(file_refs);
            }
        } else if ft.is_dir() {
            scan_dir_recursive(&path, known_hashes, refs)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_hash(fill: char) -> String {
        format!("blake3:{}", fill.to_string().repeat(HEX_HASH_LEN))
    }

    fn known(hashes: &[&str]) -> BTreeSet<String> {
        hashes.iter().map(|h| h.to_string()).collect()
    }

    #[test]
    fn known_hash_inside_text_is_found() {
        let h = store_hash('a');
        let content = format!("see {h} for the output");
        let refs = scan_file_refs(content.as_bytes(), &known(&[&h]));
        assert_eq!(refs, BTreeSet::from([h.clone()]));
    }

    #[test]
    fn hash_missing_from_known_set_is_ignored() {
        let h = store_hash('a');
        let content = format!("ref {h}");
        assert!(scan_file_refs(content.as_bytes(), &known(&[])).is_empty());
    }

    #[test]
    fn hash_ending_exactly_at_end_of_text_is_found() {
        let h = store_hash('b');
        assert_eq!(scan_file_refs(h.as_bytes(), &known(&[&h])).len(), 1);
    }

    #[test]
    fn truncated_hash_is_not_a_reference() {
        let short = format!("blake3:{}", "c".repeat(HEX_HASH_LEN - 1));
        let content = format!("tail {short}");
        assert!(scan_file_refs(content.as_bytes(), &known(&[&short])).is_empty());
    }

    #[test]
    fn non_hex_candidate_is_rejected_even_if_known() {
        let bad = format!("blake3:{}g{}", "d".repeat(10), "d".repeat(53));
        assert!(!is_valid_blake3_hash(&bad));
        assert!(scan_file_refs(bad.as_bytes(), &known(&[&bad])).is_empty());
    }

    #[test]
    fn repeated_hash_is_recorded_once() {
        let h = store_hash('e');
        let content = format!("{h} {h}");
        assert_eq!(scan_file_refs(content.as_bytes(), &known(&[&h])).len(), 1);
    }
}
