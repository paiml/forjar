//! The ONE canonical receipt path (FLOW-011 §10 T1): `handoff/receipts/<pr>/<patch-id>.json`, until T3 moves
//! receipts into git notes. The signer writes it and the feeder reads it, so there is nowhere for a receipt to be
//! "not found" except that it was never written. A receipt under `/tmp` or a scratchpad does not count.
//!
//! Until the receipt schema ships, the old format under `handoff/` is accepted ([`Location::Legacy`],
//! b9). Everything else is [`Location::Outside`]. A patch id is lowercase hex (git's 40, or 64 for sha-256
//! repos), which is also what keeps `..` and `/` out of the path.

pub const ROOT: &str = "handoff/receipts";

fn is_patch_id(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The canonical path for a PR's patch-id receipt, or `None` when `patch_id` is not a patch id.
#[must_use]
pub fn canonical(pr: u64, patch_id: &str) -> Option<String> {
    is_patch_id(patch_id).then(|| format!("{ROOT}/{pr}/{patch_id}.json"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    Canonical,
    /// Old format somewhere under `handoff/`: accepted until the schema ships.
    Legacy,
    Outside,
}

/// Judge a repo-relative path. A path with a `..` component is never inside anything.
#[must_use]
pub fn locate(path: &str) -> Location {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.contains(&"..") {
        return Location::Outside;
    }
    if let ["handoff", "receipts", pr, file] = parts.as_slice() {
        let id = file.strip_suffix(".json").unwrap_or("");
        if !pr.is_empty() && pr.bytes().all(|b| b.is_ascii_digit()) && is_patch_id(id) {
            return Location::Canonical;
        }
    }
    if parts.first() == Some(&"handoff") && parts.len() > 1 {
        Location::Legacy
    } else {
        Location::Outside
    }
}

#[cfg(test)]
mod tests;
