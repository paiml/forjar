//! FJ-2403/E16: the build cache of `forjar build` — a BLAKE3 key over every
//! input of the layers, stored next to the layout. Split out of `build_image.rs`.

use super::build_image_base::hash_base_identity;
use super::build_image_exec::{hash_exec_inputs, ExecDecl};
use crate::core::store::image_assembler::BaseLayout;
use crate::core::store::layer_builder::LayerEntry;

/// FJ-2403/E16: Compute a BLAKE3 hash of all layer input content.
///
/// PMAT-989: the base layout's identity is part of the key, so a changed base
/// misses the cache and an unchanged one still hits.
pub(super) fn compute_layer_input_hash(
    layer_entries: &[Vec<LayerEntry>],
    base: Option<&BaseLayout>,
    exec: Option<&ExecDecl>,
    entrypoint: &[String],
) -> String {
    let mut hasher = blake3::Hasher::new();
    hash_base_identity(&mut hasher, base);
    hash_exec_inputs(&mut hasher, exec, entrypoint);
    for entries in layer_entries {
        for entry in entries {
            hasher.update(entry.path.as_bytes());
            hasher.update(&entry.content);
            hasher.update(&entry.mode.to_le_bytes());
        }
    }
    hasher.finalize().to_hex().to_string()
}

/// FJ-2403/E16: Check if a cached build with the same input hash exists.
/// Returns a cache-hit message if found, None otherwise.
pub(super) fn check_build_cache(output_dir: &std::path::Path, input_hash: &str) -> Option<String> {
    let cache_path = output_dir.join("build-cache.hash");
    let cached_hash = std::fs::read_to_string(&cache_path).ok()?;
    if cached_hash.trim() == input_hash {
        let metrics_path = output_dir.join("build-metrics.json");
        if metrics_path.exists() {
            return Some(format!(
                "Layer inputs unchanged (hash: {:.16}…), skipping rebuild",
                input_hash
            ));
        }
    }
    None
}

/// FJ-2403/E16: Write the input hash for cache checking on next build.
pub(super) fn write_build_cache(output_dir: &std::path::Path, input_hash: &str) {
    let cache_path = output_dir.join("build-cache.hash");
    let _ = std::fs::write(cache_path, input_hash);
}

#[cfg(test)]
mod tests_cache_hit_miss {
    use super::*;

    #[test]
    fn hit_when_hash_matches_and_metrics_exist() {
        let dir = tempfile::tempdir().unwrap();
        write_build_cache(dir.path(), "abcdef0123456789ff");
        std::fs::write(dir.path().join("build-metrics.json"), "{}").unwrap();
        let msg = check_build_cache(dir.path(), "abcdef0123456789ff");
        assert!(msg.unwrap().contains("skipping rebuild"));
    }

    #[test]
    fn miss_when_hash_differs() {
        let dir = tempfile::tempdir().unwrap();
        write_build_cache(dir.path(), "aaaa");
        std::fs::write(dir.path().join("build-metrics.json"), "{}").unwrap();
        assert!(check_build_cache(dir.path(), "bbbb").is_none());
    }

    #[test]
    fn miss_when_metrics_absent_even_if_hash_matches() {
        let dir = tempfile::tempdir().unwrap();
        write_build_cache(dir.path(), "aaaa");
        assert!(check_build_cache(dir.path(), "aaaa").is_none());
    }

    #[test]
    fn miss_when_no_cache_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("build-metrics.json"), "{}").unwrap();
        assert!(check_build_cache(dir.path(), "aaaa").is_none());
    }

    #[test]
    fn hit_ignores_trailing_whitespace_in_stored_hash() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("build-cache.hash"), "aaaa\n").unwrap();
        std::fs::write(dir.path().join("build-metrics.json"), "{}").unwrap();
        assert!(check_build_cache(dir.path(), "aaaa").is_some());
    }
}

#[cfg(test)]
mod tests_layer_input_hash {
    use super::*;
    use crate::core::store::layer_builder::LayerEntry;

    fn entry(path: &str, content: &[u8], mode: u32) -> LayerEntry {
        LayerEntry {
            path: path.to_string(),
            content: content.to_vec(),
            mode,
            is_dir: false,
            link_target: None,
        }
    }

    fn hash_of(layers: Vec<Vec<LayerEntry>>) -> String {
        compute_layer_input_hash(&layers, None, None, &[])
    }

    #[test]
    fn no_layers_hash_to_the_empty_blake3_digest() {
        let empty = blake3::Hasher::new().finalize().to_hex().to_string();
        assert_eq!(hash_of(vec![]), empty);
    }

    #[test]
    fn identical_layers_hash_identically() {
        let a = hash_of(vec![vec![entry("etc/app/config.yaml", b"port=80", 0o644)]]);
        let b = hash_of(vec![vec![entry("etc/app/config.yaml", b"port=80", 0o644)]]);
        assert_eq!(a, b);
    }

    #[test]
    fn mode_one_step_either_side_changes_the_hash() {
        let below = hash_of(vec![vec![entry("srv/media/run.sh", b"echo", 0o643)]]);
        let at = hash_of(vec![vec![entry("srv/media/run.sh", b"echo", 0o644)]]);
        let above = hash_of(vec![vec![entry("srv/media/run.sh", b"echo", 0o645)]]);
        assert_ne!(below, at, "0o643 and 0o644 must key differently");
        assert_ne!(at, above, "0o644 and 0o645 must key differently");
        assert_ne!(below, above, "0o643 and 0o645 must key differently");
    }

    #[test]
    fn path_changes_the_hash_with_content_and_mode_held() {
        let a = hash_of(vec![vec![entry("etc/app/a.conf", b"same", 0o600)]]);
        let b = hash_of(vec![vec![entry("srv/media/b.conf", b"same", 0o600)]]);
        assert_ne!(a, b);
    }

    #[test]
    fn content_changes_the_hash_with_path_and_mode_held() {
        let a = hash_of(vec![vec![entry("srv/media/x", b"alpha", 0o600)]]);
        let b = hash_of(vec![vec![entry("srv/media/x", b"beta", 0o600)]]);
        assert_ne!(a, b);
    }

    #[test]
    fn entry_order_within_a_layer_changes_the_hash() {
        let ab = hash_of(vec![vec![
            entry("srv/media/a", b"1", 0o644),
            entry("srv/media/b", b"2", 0o644),
        ]]);
        let ba = hash_of(vec![vec![
            entry("srv/media/b", b"2", 0o644),
            entry("srv/media/a", b"1", 0o644),
        ]]);
        assert_ne!(ab, ba);
    }
}
