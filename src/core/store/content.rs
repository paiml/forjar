//! GH-236: the digest of the bytes a store entry HOLDS.
//!
//! The store has always been able to answer "has this recipe with these inputs
//! already been built?" — that is what `path::store_path` computes, and it is
//! what makes staleness detection and cache lookup work. It could not answer
//! "are these bytes the bytes we produced?", because nothing ever recorded a
//! digest of a produced byte. Rewriting `<entry>/content/out.mp4` in place
//! changed nothing any API could observe.
//!
//! This is the second address, computed alongside the first, never instead of
//! it. `store_path` is untouched: changing it would re-address every entry
//! already on disk.

use std::path::Path;

/// BLAKE3 over an entry's `content/` tree.
///
/// Delegates to [`crate::tripwire::hasher::hash_directory`] deliberately, and
/// NOT to `provider_exec::hash_staging_dir`, even though the latter also hashes
/// a tree and was the issue's suggestion. Two reasons:
///
/// 1. `hash_staging_dir`'s walker does `std::fs::read(&path)` — it slurps each
///    whole file into RAM. The workload this issue exists for is a 149.9 GiB
///    store of rendered mp4; verifying it that way would OOM. `hash_directory`
///    streams at `STREAM_BUF_SIZE`.
/// 2. `hash_staging_dir` is the import path's live ADDRESS function. Changing
///    what it returns re-addresses every entry `forjar store-import` ever wrote.
///
/// An absent `content/` is an error, not an empty digest: a malformed entry
/// must not be sealable.
pub fn content_hash(content_dir: &Path) -> Result<String, String> {
    if !content_dir.is_dir() {
        return Err(format!(
            "no content directory at {} — an entry with no content cannot be sealed",
            content_dir.display()
        ));
    }
    crate::tripwire::hasher::hash_directory(content_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn missing_content_dir_is_an_error_naming_the_path() {
        let root = tempfile::tempdir().unwrap();
        let absent = root.path().join("content");
        let err = content_hash(&absent).unwrap_err();
        assert!(err.contains("no content directory"), "got: {err}");
        assert!(err.contains(&absent.display().to_string()), "got: {err}");
    }

    #[test]
    fn content_path_that_is_a_file_is_an_error() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("content");
        fs::write(&file, b"not a directory").unwrap();
        assert!(content_hash(&file).is_err());
    }

    #[test]
    fn digest_matches_the_tripwire_directory_hash() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("out.bin"), b"alpha").unwrap();
        let got = content_hash(root.path()).unwrap();
        assert!(got.starts_with("blake3:"), "got: {got}");
        assert_eq!(
            got,
            crate::tripwire::hasher::hash_directory(root.path()).unwrap()
        );
    }

    #[test]
    fn digest_changes_when_a_file_byte_changes() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("out.bin");
        fs::write(&file, b"alpha").unwrap();
        let before = content_hash(root.path()).unwrap();
        fs::write(&file, b"alphb").unwrap();
        assert_ne!(before, content_hash(root.path()).unwrap());
    }

    #[test]
    fn digest_changes_when_identical_bytes_are_renamed() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("out.bin");
        fs::write(&file, b"alpha").unwrap();
        let before = content_hash(root.path()).unwrap();
        fs::rename(&file, root.path().join("other.bin")).unwrap();
        assert_ne!(before, content_hash(root.path()).unwrap());
    }

    #[test]
    fn empty_content_dir_hashes_without_error() {
        let root = tempfile::tempdir().unwrap();
        let got = content_hash(root.path()).unwrap();
        assert!(got.starts_with("blake3:"), "got: {got}");
    }
}
