//! Demonstrates FJ-2101 container build types: OCI layers, dual digest, build plans.

use forjar::core::types::{
    BaseImageRef, DualDigest, ImageBuildPlan, LayerCacheEntry, LayerStrategy, OciBuildResult,
    OciCompression, OciLayerConfig, WhiteoutEntry,
};

fn main() {
    demo_layer_config_and_cache();
    demo_image_build_plan();
    demo_multi_tier();
    demo_oci_layout();
    demo_layer_pipeline();
}

fn demo_layer_config_and_cache() {
    // OCI layer configuration
    println!("=== OCI Layer Config ===");
    let config = OciLayerConfig::default();
    println!("  Compression:   {}", config.compression);
    println!("  Deterministic: {}", config.deterministic);
    println!("  Epoch mtime:   {}", config.epoch_mtime);

    // Dual digest (BLAKE3 + SHA-256)
    println!("\n=== Dual Digest ===");
    let digest = DualDigest {
        blake3: "a1b2c3d4e5f60718".into(),
        sha256: "deadbeef01234567890abcdef0123456".into(),
        size_bytes: 2_097_152,
    };
    println!("  OCI:    {}", digest.oci_digest());
    println!("  Forjar: {}", digest.forjar_digest());
    println!("  Display: {digest}");

    // Layer cache entry
    println!("\n=== Layer Cache ===");
    let entry = LayerCacheEntry {
        content_hash: "blake3:abc123".into(),
        oci_digest: "sha256:def456".into(),
        compressed_size: 1_048_576,
        uncompressed_size: 4_194_304,
        compression: OciCompression::Gzip,
        store_path: "store/abc123/layer.tar.gz".into(),
    };
    println!(
        "  {} -> {} ({} -> {} bytes)",
        entry.content_hash, entry.store_path, entry.uncompressed_size, entry.compressed_size,
    );
}

fn demo_image_build_plan() {
    // Image build plan
    println!("\n=== Image Build Plan ===");
    let plan = ImageBuildPlan {
        tag: "myapp:v1.2.3".into(),
        base_image: Some("ubuntu:22.04".into()),
        layers: vec![
            LayerStrategy::Packages {
                names: vec!["nginx".into(), "curl".into(), "jq".into()],
            },
            LayerStrategy::Files {
                paths: vec![
                    "/etc/nginx/nginx.conf".into(),
                    "/etc/nginx/sites-enabled/default".into(),
                ],
            },
            LayerStrategy::Build {
                command: "cargo build --release".into(),
                workdir: Some("/src".into()),
            },
        ],
        labels: vec![
            ("maintainer".into(), "team@example.com".into()),
            ("version".into(), "1.2.3".into()),
        ],
        entrypoint: Some(vec![
            "/usr/sbin/nginx".into(),
            "-g".into(),
            "daemon off;".into(),
        ]),
    };
    println!("  Tag:    {}", plan.tag);
    println!("  Base:   {:?}", plan.base_image);
    println!("  Layers: {}", plan.layer_count());
    println!("  Scratch: {}", plan.is_scratch());

    // Base image reference
    println!("\n=== Base Image Resolution ===");
    for ref_str in [
        "ubuntu:22.04",
        "ghcr.io/org/app:v1",
        "localhost:5000/myimage",
    ] {
        let img = BaseImageRef::new(ref_str);
        println!("  {} -> registry: {}", ref_str, img.registry());
    }

    // Whiteout entries (overlay-to-OCI conversion)
    println!("\n=== Whiteout Conversion ===");
    let entries = vec![
        WhiteoutEntry::FileDelete {
            path: "etc/nginx/old.conf".into(),
        },
        WhiteoutEntry::OpaqueDir {
            path: "var/cache/apt".into(),
        },
    ];
    for w in &entries {
        println!("  {:?} -> {}", w, w.oci_path());
    }

    // Build result
    println!("\n=== Build Result ===");
    let result = OciBuildResult {
        tag: "myapp:v1.2.3".into(),
        manifest_digest: "sha256:abc123def456".into(),
        layer_count: 3,
        total_size: 75 * 1024 * 1024,
        duration_secs: 23.4,
        layout_path: "out/oci-layout".into(),
    };
    println!("  {result}");
    println!("  Size: {:.1} MB", result.size_mb());
}

fn demo_multi_tier() {
    // Multi-tier layer stacking
    println!("\n=== Multi-Tier Layer Stacking ===");
    let multi_plan = ImageBuildPlan {
        tag: "app:latest".into(),
        base_image: Some("ubuntu:22.04".into()),
        layers: vec![
            LayerStrategy::Packages {
                names: vec!["nginx".into(), "curl".into()],
            },
            LayerStrategy::Build {
                command: "make install".into(),
                workdir: Some("/src".into()),
            },
            LayerStrategy::Files {
                paths: vec!["/etc/app/config.yaml".into()],
            },
        ],
        labels: vec![("maintainer".into(), "team@example.com".into())],
        entrypoint: None,
    };
    for (tier, strategy) in multi_plan.tier_plan() {
        let desc = match strategy {
            LayerStrategy::Packages { names } => format!("packages: {}", names.join(", ")),
            LayerStrategy::Build { command, .. } => format!("build: {command}"),
            LayerStrategy::Files { paths } => format!("files: {}", paths.join(", ")),
            LayerStrategy::Derivation { store_path } => format!("derivation: {store_path}"),
        };
        println!("  Tier {tier}: {desc}");
    }
}

fn demo_oci_layout() {
    // OCI layout plan generation
    println!("\n=== OCI Layout Plan ===");
    let layout_steps = forjar::core::store::sandbox_exec::oci_layout_plan(
        std::path::Path::new("/tmp/oci-output"),
        "myapp:v1.2.3",
    );
    for step in &layout_steps {
        println!("  Step {}: {}", step.step, step.description);
        if let Some(cmd) = &step.command {
            println!("    cmd: {cmd}");
        }
    }
}

fn demo_layer_pipeline() {
    // SHA-256 + gzip compression (OCI layer pipeline)
    println!("\n=== OCI Layer Pipeline ===");
    let layer_data = b"sample layer content for OCI image";
    let digest = forjar::core::store::sandbox_exec::sha256_digest(layer_data);
    println!("  DiffID (uncompressed): {digest}");
    let compressed = forjar::core::store::sandbox_exec::gzip_compress(layer_data).unwrap();
    let compressed_digest = forjar::core::store::sandbox_exec::sha256_digest(&compressed);
    println!("  Digest (compressed):   {compressed_digest}");
    println!(
        "  Compression: {} -> {} bytes ({:.0}% ratio)",
        layer_data.len(),
        compressed.len(),
        compressed.len() as f64 / layer_data.len() as f64 * 100.0,
    );
}
