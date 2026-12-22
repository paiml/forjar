//! FJ-2403/E16: the build cache of `forjar build` — a BLAKE3 key over every
//! input of the layers, stored next to the layout. Split out of `build_image.rs`.

use super::build_image_base::hash_base_identity;
use super::build_image_exec::{hash_exec_inputs, ExecDecl};
use crate::core::store::image_assembler::BaseLayout;
use crate::core::store::layer_builder::LayerEntry;

/// Names the key's byte format. Change it whenever that format changes, so that
/// a key stored by another version misses.
const KEY_VERSION: &[u8] = b"forjar-image-cache-v2\0";

/// Feed a variable-length field into the key, its length first, so that it
/// cannot run into the next one.
pub(super) fn put_bytes(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    put_count(hasher, bytes.len());
    hasher.update(bytes);
}

/// Feed a length, or the number of items in the list that follows, into the key.
pub(super) fn put_count(hasher: &mut blake3::Hasher, count: usize) {
    hasher.update(&(count as u64).to_le_bytes());
}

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
    hasher.update(KEY_VERSION);
    hash_base_identity(&mut hasher, base);
    hash_exec_inputs(&mut hasher, exec, entrypoint);
    put_count(&mut hasher, layer_entries.len());
    for entries in layer_entries {
        put_count(&mut hasher, entries.len());
        for entry in entries {
            put_bytes(&mut hasher, entry.path.as_bytes());
            put_bytes(&mut hasher, &entry.content);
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
        let empty = blake3::hash(&[KEY_VERSION, &[0; 32]].concat())
            .to_hex()
            .to_string();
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

/// Pairs of different inputs that shared a key when fields had no lengths.
#[cfg(test)]
mod tests_key_collisions {
    use super::*;
    use crate::core::store::base_image::BaseImageLayers;
    use crate::core::types::{OciDescriptor, OciRuntimeConfig};

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn layers_key(layers: &[Vec<LayerEntry>]) -> String {
        compute_layer_input_hash(layers, None, None, &[])
    }

    fn base(layers: &[&str], diff_ids: &[&str], architecture: &str, os: &str) -> BaseLayout {
        let descriptor = |d: &&str| OciDescriptor::gzip_layer(d.to_string(), 1);
        BaseLayout {
            layout_dir: std::path::PathBuf::new(),
            layers: BaseImageLayers {
                layers: layers.iter().map(descriptor).collect(),
                diff_ids: strings(diff_ids),
                history: vec![],
                architecture: architecture.into(),
                os: os.into(),
                config: OciRuntimeConfig::default(),
            },
        }
    }

    fn base_key(b: &BaseLayout) -> String {
        compute_layer_input_hash(&[], Some(b), None, &[])
    }

    fn exec(provider: &str, packages: &[&str], command: Option<&str>) -> ExecDecl {
        ExecDecl {
            provider: provider.into(),
            packages: strings(packages),
            command: command.map(str::to_string),
        }
    }

    fn exec_key(decl: &ExecDecl, entrypoint: &[&str]) -> String {
        compute_layer_input_hash(&[], None, Some(decl), &strings(entrypoint))
    }

    #[test]
    fn path_does_not_run_into_content() {
        let a = layers_key(&[vec![LayerEntry::file("ab", b"c", 0o644)]]);
        assert_ne!(a, layers_key(&[vec![LayerEntry::file("a", b"bc", 0o644)]]));
    }

    #[test]
    fn one_layer_of_two_entries_is_not_two_layers() {
        let a = LayerEntry::file("a", b"1", 0o644);
        let b = LayerEntry::file("b", b"2", 0o644);
        let one = layers_key(&[vec![a.clone(), b.clone()]]);
        assert_ne!(one, layers_key(&[vec![a], vec![b]]));
    }

    #[test]
    fn an_added_empty_layer_changes_the_key() {
        let a = || LayerEntry::file("a", b"1", 0o644);
        assert_ne!(layers_key(&[vec![a()]]), layers_key(&[vec![a()], vec![]]));
    }

    #[test]
    fn base_layer_digest_does_not_run_into_diff_ids() {
        let a = base_key(&base(&["d1", "d2"], &["d3"], "amd64", "linux"));
        assert_ne!(a, base_key(&base(&["d1"], &["d2", "d3"], "amd64", "linux")));
    }

    #[test]
    fn base_architecture_does_not_run_into_os() {
        let a = base_key(&base(&[], &[], "x\0y", "z"));
        assert_ne!(a, base_key(&base(&[], &[], "x", "y\0z")));
    }

    #[test]
    fn a_base_is_not_a_layer_entry() {
        let with_base = base_key(&base(&[], &[], "x", "y"));
        let mode = u32::from_le_bytes(*b"{}[]");
        let entry = LayerEntry::file("forjar-base-v1", b"\0x\0y\0", mode);
        assert_ne!(with_base, layers_key(&[vec![entry]]));
    }

    #[test]
    fn exec_provider_does_not_run_into_packages() {
        let a = exec_key(&exec("apt", &["jq"], None), &[]);
        assert_ne!(a, exec_key(&exec("apt\0jq", &[], None), &[]));
    }

    #[test]
    fn exec_packages_do_not_run_into_command() {
        let a = exec_key(&exec("apt", &["\x01x"], None), &[]);
        assert_ne!(a, exec_key(&exec("apt", &[], Some("x\0\x01")), &[]));
    }

    #[test]
    fn exec_command_does_not_run_into_entrypoint() {
        let a = exec_key(&exec("apt", &[], Some("x")), &["e"]);
        let joined = exec("apt", &[], Some("x\0forjar-entrypoint-v1\0e"));
        assert_ne!(a, exec_key(&joined, &[]));
    }

    #[test]
    fn exec_steps_are_not_a_layer_entry() {
        let mode = u32::from_le_bytes(*b"rue\0");
        let entry = LayerEntry::file("forjar-exec-v1", b"\0apt\0\x01t", mode);
        let steps = exec_key(&exec("apt", &[], Some("true")), &[]);
        assert_ne!(steps, layers_key(&[vec![entry]]));
    }

    #[test]
    fn entrypoint_arguments_do_not_run_into_each_other() {
        let key = |e: &[&str]| compute_layer_input_hash(&[], None, None, &strings(e));
        assert_ne!(key(&["a", "b"]), key(&["a\0b"]));
    }

    #[test]
    fn entrypoint_does_not_run_into_layers() {
        let layers = [vec![LayerEntry::file("b", b"", 0o100)]];
        let a = compute_layer_input_hash(&layers, None, None, &strings(&["a"]));
        let args = strings(&["a", "b@", "", ""]);
        assert_ne!(a, compute_layer_input_hash(&[], None, None, &args));
    }

    #[test]
    fn every_field_carries_its_length_and_every_list_its_count() {
        let n = |count: u64| count.to_le_bytes().to_vec();
        let f = |field: &str| [n(field.len() as u64), field.into()].concat();
        let expected = [
            b"forjar-image-cache-v2\0".to_vec(),
            // base: present, layer digests, diff_ids, arch, os, config, history
            [n(1), n(2), f("d1"), f("d2"), n(1), f("d3")].concat(),
            [f("amd64"), f("linux"), f("{}"), f("[]")].concat(),
            // steps: present, provider, packages, command; then the entrypoint
            [n(1), f("apt"), n(2), f("jq"), f("curl"), f("true")].concat(),
            [n(1), f("/bin/a")].concat(),
            // two layers: one entry, then none
            [n(2), n(1), f("etc/a"), f("port=80")].concat(),
            [0o644u32.to_le_bytes().to_vec(), n(0)].concat(),
        ]
        .concat();
        let key = compute_layer_input_hash(
            &[vec![LayerEntry::file("etc/a", b"port=80", 0o644)], vec![]],
            Some(&base(&["d1", "d2"], &["d3"], "amd64", "linux")),
            Some(&exec("apt", &["jq", "curl"], Some("true"))),
            &strings(&["/bin/a"]),
        );
        assert_eq!(key, blake3::hash(&expected).to_hex().to_string());
    }
}
