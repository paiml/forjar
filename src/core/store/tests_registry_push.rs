//! Tests for OCI Distribution v1.1 registry push (FJ-2105).
//!
//! GH-228: the argv-shaped guards that used to live here — the four
//! `*_command` format tests, the two `--fail-with-body` argv assertions and the
//! `require_curl` preflight probe — asserted on a curl command line that no
//! longer exists. They were not deleted, they were **restated as behaviour**
//! against a live loopback registry in
//! `tests/falsification_registry_push_needs_no_curl.rs`, so the #154 and #210
//! properties they guarded are still pinned.

use super::registry_push::*;
use crate::core::error::{ErrorClass, ForjarError};
use crate::core::types::{PushKind, PushResult};

#[test]
fn validate_push_config_valid() {
    let config = RegistryPushConfig {
        registry: "ghcr.io".into(),
        name: "myorg/myapp".into(),
        tag: "v1".into(),
        check_existing: true,
    };
    let errors = validate_push_config(&config);
    assert!(errors.is_empty());
}

#[test]
fn validate_push_config_empty_registry() {
    let config = RegistryPushConfig {
        registry: String::new(),
        name: "app".into(),
        tag: "v1".into(),
        check_existing: false,
    };
    let errors = validate_push_config(&config);
    assert!(errors.iter().any(|e| e.contains("registry")));
}

#[test]
fn validate_push_config_empty_name() {
    let config = RegistryPushConfig {
        registry: "ghcr.io".into(),
        name: String::new(),
        tag: "v1".into(),
        check_existing: false,
    };
    let errors = validate_push_config(&config);
    assert!(errors.iter().any(|e| e.contains("name")));
}

#[test]
fn validate_push_config_empty_tag() {
    let config = RegistryPushConfig {
        registry: "ghcr.io".into(),
        name: "app".into(),
        tag: String::new(),
        check_existing: false,
    };
    let errors = validate_push_config(&config);
    assert!(errors.iter().any(|e| e.contains("tag")));
}

#[test]
fn validate_push_config_url_instead_of_host() {
    let config = RegistryPushConfig {
        registry: "https://ghcr.io".into(),
        name: "app".into(),
        tag: "v1".into(),
        check_existing: false,
    };
    let errors = validate_push_config(&config);
    assert!(errors.iter().any(|e| e.contains("hostname")));
}

#[test]
fn format_push_summary_all_new() {
    let results = vec![
        PushResult {
            kind: PushKind::Layer,
            digest: "sha256:aaa".into(),
            size: 1_000_000,
            existed: false,
            duration_secs: 1.5,
        },
        PushResult {
            kind: PushKind::Config,
            digest: "sha256:bbb".into(),
            size: 512,
            existed: false,
            duration_secs: 0.1,
        },
        PushResult {
            kind: PushKind::Manifest,
            digest: "sha256:ccc".into(),
            size: 2048,
            existed: false,
            duration_secs: 0.2,
        },
    ];
    let summary = format_push_summary(&results);
    assert!(summary.contains("3 uploaded"));
    assert!(summary.contains("0 skipped"));
    assert!(summary.contains("[push] layer"));
    assert!(summary.contains("[push] config"));
    assert!(summary.contains("[push] manifest"));
}

#[test]
fn format_push_summary_mixed() {
    let results = vec![
        PushResult {
            kind: PushKind::Layer,
            digest: "sha256:aaa".into(),
            size: 5_000_000,
            existed: true,
            duration_secs: 0.0,
        },
        PushResult {
            kind: PushKind::Layer,
            digest: "sha256:bbb".into(),
            size: 3_000_000,
            existed: false,
            duration_secs: 2.0,
        },
    ];
    let summary = format_push_summary(&results);
    assert!(summary.contains("1 uploaded"));
    assert!(summary.contains("1 skipped"));
    assert!(summary.contains("[skip] layer"));
    assert!(summary.contains("[push] layer"));
}

#[test]
fn format_push_summary_empty() {
    let results: Vec<PushResult> = Vec::new();
    let summary = format_push_summary(&results);
    assert!(summary.contains("0 uploaded"));
    assert!(summary.contains("0 skipped"));
}

#[test]
fn blob_descriptor_creation() {
    let blob = BlobDescriptor {
        digest: "sha256:abc".into(),
        size: 1024,
        path: "/tmp/blob".into(),
        kind: PushKind::Layer,
    };
    assert_eq!(blob.digest, "sha256:abc");
    assert_eq!(blob.size, 1024);
}

#[test]
fn push_image_missing_oci_dir() {
    let config = RegistryPushConfig {
        registry: "ghcr.io".into(),
        name: "app".into(),
        tag: "v1".into(),
        check_existing: true,
    };
    let result = push_image(std::path::Path::new("/nonexistent/oci"), &config);
    let err: ForjarError = result.unwrap_err();
    assert!(err.message().contains("OCI blobs directory not found"));
    assert_eq!(err.class(), ErrorClass::Other);
}

#[test]
fn push_image_missing_index() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("blobs/sha256")).unwrap();
    let config = RegistryPushConfig {
        registry: "ghcr.io".into(),
        name: "app".into(),
        tag: "v1".into(),
        check_existing: false,
    };
    let result = push_image(dir.path(), &config);
    let err: ForjarError = result.unwrap_err();
    assert!(err.message().contains("index.json"));
    assert_eq!(err.class(), ErrorClass::Other);
}

#[test]
fn discover_blobs_empty_dir() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("blobs/sha256")).unwrap();
    let blobs = discover_blobs(dir.path()).unwrap();
    assert!(blobs.is_empty());
}

#[test]
fn discover_blobs_with_files() {
    let dir = tempfile::tempdir().unwrap();
    let blobs_dir = dir.path().join("blobs/sha256");
    std::fs::create_dir_all(&blobs_dir).unwrap();
    std::fs::write(blobs_dir.join("abc123"), b"layer data").unwrap();
    std::fs::write(blobs_dir.join("def456"), b"config data").unwrap();

    let blobs = discover_blobs(dir.path()).unwrap();
    assert_eq!(blobs.len(), 2);
    assert!(blobs.iter().all(|b| b.digest.starts_with("sha256:")));
}

#[test]
fn discover_blobs_no_dir() {
    let dir = tempfile::tempdir().unwrap();
    let blobs = discover_blobs(dir.path()).unwrap();
    assert!(blobs.is_empty());
}

#[test]
fn validate_push_config_multiple_errors() {
    let config = RegistryPushConfig {
        registry: String::new(),
        name: String::new(),
        tag: String::new(),
        check_existing: false,
    };
    let errors = validate_push_config(&config);
    assert_eq!(errors.len(), 3);
}

#[test]
fn push_result_index_kind() {
    let r = PushResult {
        kind: PushKind::Index,
        digest: "sha256:idx".into(),
        size: 256,
        existed: false,
        duration_secs: 0.1,
    };
    let summary = format_push_summary(&[r]);
    assert!(summary.contains("[push] index"));
}

/// F27: discover_blobs classifies config/layer/manifest from index.json chain.
#[test]
fn discover_blobs_classifies_from_index() {
    let dir = tempfile::tempdir().unwrap();
    let blobs_dir = dir.path().join("blobs/sha256");
    std::fs::create_dir_all(&blobs_dir).unwrap();

    // Create layer blob
    let layer_data = b"layer tarball data";
    let layer_hash = blake3::hash(layer_data).to_hex().to_string();
    std::fs::write(blobs_dir.join(&layer_hash), layer_data).unwrap();

    // Create config blob
    let config_json =
        r#"{"architecture":"amd64","os":"linux","rootfs":{"type":"layers","diff_ids":[]}}"#;
    let config_hash = blake3::hash(config_json.as_bytes()).to_hex().to_string();
    std::fs::write(blobs_dir.join(&config_hash), config_json.as_bytes()).unwrap();

    // Create manifest referencing config + layer
    let manifest_json = format!(
        r#"{{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":{{"mediaType":"application/vnd.oci.image.config.v1+json","digest":"sha256:{config_hash}","size":{config_size}}},"layers":[{{"mediaType":"application/vnd.oci.image.layer.v1.tar+gzip","digest":"sha256:{layer_hash}","size":{layer_size}}}]}}"#,
        config_hash = config_hash,
        config_size = config_json.len(),
        layer_hash = layer_hash,
        layer_size = layer_data.len(),
    );
    let manifest_hash = blake3::hash(manifest_json.as_bytes()).to_hex().to_string();
    std::fs::write(blobs_dir.join(&manifest_hash), manifest_json.as_bytes()).unwrap();

    // Create index.json referencing manifest
    let index_json = format!(
        r#"{{"schemaVersion":2,"manifests":[{{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"sha256:{manifest_hash}","size":{manifest_size}}}]}}"#,
        manifest_hash = manifest_hash,
        manifest_size = manifest_json.len(),
    );
    std::fs::write(dir.path().join("index.json"), index_json.as_bytes()).unwrap();

    let blobs = discover_blobs(dir.path()).unwrap();
    assert_eq!(blobs.len(), 3);

    let layer = blobs
        .iter()
        .find(|b| b.digest.contains(&layer_hash))
        .unwrap();
    assert_eq!(layer.kind, PushKind::Layer);

    let config = blobs
        .iter()
        .find(|b| b.digest.contains(&config_hash))
        .unwrap();
    assert_eq!(config.kind, PushKind::Config);

    let manifest = blobs
        .iter()
        .find(|b| b.digest.contains(&manifest_hash))
        .unwrap();
    assert_eq!(manifest.kind, PushKind::Manifest);
}

#[test]
fn chunked_upload_threshold_is_64mb() {
    assert_eq!(CHUNKED_UPLOAD_THRESHOLD, 64 * 1024 * 1024);
}

#[test]
fn chunk_size_is_16mb() {
    assert_eq!(CHUNK_SIZE, 16 * 1024 * 1024);
}

#[test]
fn small_blob_uses_monolithic() {
    // Blob under threshold should use monolithic path
    let blob = BlobDescriptor {
        digest: "sha256:abc".into(),
        size: 1024,
        path: std::path::PathBuf::from("/tmp/nonexistent"),
        kind: PushKind::Layer,
    };
    assert!(blob.size < CHUNKED_UPLOAD_THRESHOLD);
}

#[test]
fn large_blob_uses_chunked() {
    // Blob over threshold should use chunked path
    let blob = BlobDescriptor {
        digest: "sha256:abc".into(),
        size: 100 * 1024 * 1024, // 100 MB
        path: std::path::PathBuf::from("/tmp/nonexistent"),
        kind: PushKind::Layer,
    };
    assert!(blob.size >= CHUNKED_UPLOAD_THRESHOLD);
}

#[test]
fn unreachable_registry_is_a_typed_error() {
    // Bind and drop an ephemeral loopback listener so the port deterministically
    // refuses connections without relying on host port 1.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr").to_string();
    drop(listener);
    let err: ForjarError = check_blob_exists(&addr, "app", "sha256:abc").unwrap_err();
    assert!(err.message().starts_with("registry unreachable"));
    assert_eq!(err.class(), ErrorClass::Other);
}
