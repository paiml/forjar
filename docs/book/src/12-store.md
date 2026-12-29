# Content-Addressed Store

Forjar's content-addressed store provides reproducible, hermetic package
management inspired by [Nix](https://nixos.org/). Every build output is
placed under a deterministic path derived from its inputs, ensuring that
identical inputs always produce identical store paths.

## Store Model

```
/var/lib/forjar/store/
├── <blake3-hash>/
│   ├── meta.yaml       # Provenance, input hashes, output digest, timestamps
│   └── content/        # Build output (files, dirs)
└── .gc-roots/          # Symlinks to live store paths
```

### Where the store lives

`/var/lib/forjar/store` is the **system** store, used when forjar can write it.
It is not the only location — the root is resolved per process, in this order:

1. `$FORJAR_STORE`, if set. An explicit choice always wins, so a
   misconfiguration surfaces on the path you named rather than being silently
   redirected somewhere else.
2. `/var/lib/forjar/store`, when this process can write there — the system
   install, and the packaged deployment case.
3. `$XDG_DATA_HOME/forjar/store`, else `~/.local/share/forjar/store` — the
   per-user store.

Before this resolution existed the base was a compile-time constant, so an
unprivileged user could neither create the store nor point forjar elsewhere, and
every store subcommand failed with a bare `No such file or directory` (GH-239).
Any `--store-dir` flag still overrides all of the above.

A store directory that does not exist yet reads as an **empty** store, not an
error: the store is created by the first import, not by listing it. A store that
exists but cannot be read is still an error.

Store entries are **write-once**: once created, they are never modified.
Updates produce new entries with new hashes. The hash is computed from:

- Recipe hash
- Sorted input hashes (closure)
- Target architecture
- Provider identifier

## Provider Import Pipeline

External tools seed the store via the **provider import** bridge
(`src/core/store/provider_exec.rs`):

1. **Validate** import config (reference, arch, provider-specific rules)
2. **Generate** CLI command via `provider::import_command()`
   — the reference and the version are quoted, each is one word; one that begins
   with `-` or holds a control character is refused in step 1
3. **I8 gate** — validate script via bashrs (`purifier::validate_script()`)
4. **Create** staging directory
5. **Execute** via transport layer (`transport::exec_script_timeout()`)
6. **Hash** staging output (BLAKE3 composite of all files)
7. **Atomic move** staging → store (`rename()`)
8. **Write** `meta.yaml` with provenance chain

Supported providers: `apt`, `cargo`, `uv`, `nix`, `docker`, `tofu`,
`terraform`, `apr`.

## Substitution Protocol

Before building, forjar checks if the result already exists:

1. **Compute** closure hash from inputs
2. **Check local store** → `LocalHit` (skip everything)
3. **Check SSH caches** in order → `CacheHit` (pull via rsync)
4. **Cache miss** → build from scratch in sandbox
5. **Store** result locally
6. **Auto-push** to first SSH cache (if configured)

Cache transport uses SSH+rsync — no HTTP, no tokens, no TLS complexity.
See `src/core/store/cache_exec.rs` for the execution bridge.

## Sandbox Lifecycle

Sandboxed builds follow a 10-step lifecycle
(`src/core/store/sandbox_exec.rs`):

| Step | Description |
|------|-------------|
| 1 | Create PID/mount/net namespace (pepita) |
| 2 | Mount overlayfs (lower=inputs, upper=tmpfs) |
| 3 | Bind inputs read-only |
| 4 | Apply cgroup limits (memory, CPU) |
| 5 | Apply seccomp BPF (Full level: deny connect/mount/ptrace) |
| 6 | Execute bashrs-purified build script |
| 7 | Extract outputs from `$out` |
| 8 | Compute BLAKE3 hash of output directory |
| 9 | Atomic move to content-addressed store |
| 10 | Destroy namespace and clean up |

Sandbox levels:

- **Full** — no network, read-only inputs, seccomp BPF, cgroups
- **NetworkOnly** — network allowed, filesystem isolation enforced
- **Minimal** — PID/mount namespaces only
- **None** — legacy behavior (no sandbox)

## Derivation Model

A derivation takes store entries as inputs, applies a transformation
inside a sandbox, and produces a new store entry. Derivations form a
**DAG** (directed acyclic graph) — each node depends on its inputs.

```yaml
derivation:
  inputs:
    base: { store: "blake3:abc123..." }
    config: { resource: "my-config" }
  script: |
    cp -r $inputs/base/* $out/
    patch -p1 < $inputs/config/patch.diff
  sandbox:
    level: full
```

Execution: `src/core/store/derivation_exec.rs` resolves inputs, computes
closure hashes, checks for store hits, and delegates to the sandbox for
cache-miss builds.

## Two Addresses, One Entry (GH-236)

The store answers two different questions, and it needs a different digest for
each. Both are recorded; neither replaces the other.

| | Question it answers | Where it lives |
|---|---|---|
| **Input / derivation address** | *Has this recipe with these inputs already been built?* | the entry's directory name, from `path::store_path(recipe_hash, input_hashes, arch, provider)` |
| **Output / content digest** | *Are these the bytes we produced? Have I already stored these exact bytes under another name?* | `meta.output_hash`, BLAKE3 over the entry's `content/` tree |

Input addressing is what makes staleness detection and cache lookup possible;
removing it would break the store. Output addressing is what makes corruption
detection and dedup possible. Before schema 1.1 only the first existed, so
rewriting `<entry>/content/out.mp4` in place changed nothing any API could
observe: `read_meta` returned a byte-identical struct and `store_path` returned
the same address, because neither read a produced byte.

`meta.addressing` records which scheme an entry's `store_hash` came from —
`derivation` for a build, `content` for a `forjar store-import`, which addresses
by the bytes it staged. Recording it means a verifier no longer has to guess.

```bash
# Re-hash every entry's content and compare it to the digest it recorded.
# Non-zero exit on any mismatch, so this works as a cron or CI gate.
forjar store verify

# Delete mismatching entries so the next build or cache pull re-creates them.
# Never touches an unsealed (pre-1.1) entry: there is no recorded digest for it
# to be wrong about, and deleting it would destroy data on no evidence.
forjar store verify --repair
```

Four verdicts: `ok`, `MISMATCH` (the bytes are not the recorded bytes),
`unsealed` (written before schema 1.1 — reported, never counted as a failure),
`MALFORMED` (no readable `meta.yaml`, or no `content/`; counted as a failure,
because `write_meta` is part of every entry's creation).

Schema 1.1 adds `output_hash` and `addressing`. A 1.0 `meta.yaml` already on
disk still loads and reports `unsealed`.

## Garbage Collection

GC uses a **mark-and-sweep** algorithm:

1. **Roots** — profile generations, lock file pins, `.gc-roots/` symlinks
2. **Mark** — BFS from roots following `references` in `meta.yaml`
3. **Sweep** — remove unreachable entries

The execution bridge (`src/core/store/gc_exec.rs`) adds:

- Path traversal protection (prevents `../../` attacks)
- Dry-run mode (report what would be deleted)
- GC journal for recovery diagnosis
- Partial failure continuation

## Pin Resolution

Lock file pins are resolved by querying providers
(`src/core/store/pin_resolve.rs`):

| Provider | Command |
|----------|---------|
| apt | `apt-cache policy <name>` |
| cargo | `cargo search <name> --limit 1` |
| nix | `nix eval nixpkgs#<name>.version --raw` |
| uv/pip | `pip index versions <name>` |
| docker | `docker image inspect <name>` |
| apr | `apr info <name> --format version` |

## FAR Archive Format

FAR (Forjar ARchive) is a binary format for distributing store
entries, kernel contracts, and model artifacts. Layout:

```
magic(12) → manifest_len(8) → zstd(manifest_yaml)
          → chunk_count(8) → chunk_table(48*N)
          → zstd(chunks) → sig_len(8) → sig
```

Key properties:

- **Streaming decode** — manifest and chunk table are read without
  loading chunk data, enabling inspection of large archives
- **Zstd compression** — both manifest and chunks are zstd-compressed
- **BLAKE3 per-chunk hashing** — 64KB fixed-size chunks, each with
  its own BLAKE3 hash for verified streaming
- **Binary Merkle tree** — tree root hash for integrity verification
- **Kernel contract metadata** — optional field for model onboarding
  (model type, required ops, coverage percentage)

```bash
# Pack a store entry into a FAR archive
forjar archive pack blake3:abc123 -o output.far

# Inspect a FAR archive (manifest only, no data load)
forjar archive inspect output.far

# Unpack a FAR archive into the store
forjar archive unpack output.far

# Verify archive integrity
forjar archive verify output.far
```

See `cargo run --example store_far_archive` for a complete demo.

## Secret Scanning (Phase I)

All sensitive values in forjar configs must use `ENC[age,...]`
encryption. The secret scanner enforces this with 15 regex patterns:

| Pattern | Detects |
|---------|---------|
| `aws_access_key` | AKIA prefix + 16 alphanumeric |
| `aws_secret_key` | aws_secret_access_key assignments |
| `private_key_pem` | RSA/EC/DSA/OPENSSH PEM headers |
| `github_token` | ghp_/ghs_ + 36+ chars |
| `generic_api_key` | api_key/apikey assignments |
| `generic_secret` | password/secret/token assignments |
| `jwt_token` | eyJ...eyJ JWT format |
| `slack_webhook` | hooks.slack.com/services URLs |
| `gcp_service_key` | "type": "service_account" JSON |
| `stripe_key` | sk_live/sk_test + 20+ chars |
| `database_url_pass` | mysql/postgres/mongodb with password |
| `base64_private` | private.key base64 assignments |
| `hex_secret_32` | 32+ hex char secret/key values |
| `ssh_password` | sshpass -p commands |
| `age_plaintext` | AGE-SECRET-KEY-1 raw values |

Scanning is integrated into config validation (`scan_yaml_str()`) and
can be run on raw text (`scan_text()`). Age-encrypted values
(`ENC[age,...]`) bypass all pattern checks.

See `cargo run --example store_secret_scan` for a complete demo.

## Bash Provability (I8 Invariant)

**Invariant I8**: No raw shell execution — all shell is bashrs-
validated before reaching the transport layer.

Three validation levels:

1. **`validate_script()`** — lint-based, errors only (fast path)
2. **`lint_script()`** — full diagnostics including warnings
3. **`purify_script()`** — parse, purify AST, reformat (strongest)

The recommended entry point is `validate_or_purify()`: validates
first (fast path), falls back to full purification if needed.

I8 enforcement points:

- `provider_exec.rs` — provider import commands
- `sandbox_run.rs` — sandbox build scripts
- `derivation_exec.rs` — derivation scripts
- `gc_exec.rs` — GC sweep commands
- `cache_exec.rs` — cache transport commands
- `sync_exec.rs` — diff/sync commands

See `cargo run --example store_bash_provability` for a complete demo.

## Performance Benchmarks (Phase J)

Store operations are benchmarked with Criterion.rs:

```bash
# Run all store benchmarks
cargo bench --bench store_bench

# Run core benchmarks
cargo bench --bench core_bench
```

| Operation | Module | Description |
|-----------|--------|-------------|
| store_path_hash | `path.rs` | BLAKE3 composite path derivation |
| purity_classify | `purity.rs` | 4-level purity classification |
| closure_hash | `closure.rs` | Transitive dependency closure |
| repro_score | `repro_score.rs` | Reproducibility scoring |
| far_encode | `far.rs` | FAR archive binary encoding |
| far_decode | `far.rs` | FAR manifest streaming decode |
| chunk_bytes | `chunker.rs` | Fixed-size 64KB chunking |
| tree_hash | `chunker.rs` | Binary Merkle tree root |
| secret_scan | `secret_scan.rs` | 15-pattern regex detection |
| bash_validate | `purifier.rs` | bashrs I8 shell validation |

See `cargo run --example store_benchmarks` for a demo of all
benchmarked operations with timing output.

## Execution Layer (Phase L)

All store operations are bridged to actual execution via the transport
layer. Each bridge module validates commands (I8) before execution and
handles rollback on failure.

| Bridge | Module | CLI Command |
|--------|--------|-------------|
| Provider import | `provider_exec.rs` | `forjar store-import <provider> <ref>` |
| GC sweep | `gc_exec.rs` | `forjar store gc [--dry-run]` |
| Pin resolution | `pin_resolve.rs` | `forjar pin [--check]` |
| Cache transport | `cache_exec.rs` | `forjar cache push/pull` |
| Convert apply | `convert_exec.rs` | `forjar convert --reproducible --apply` |
| Store diff/sync | `sync_exec.rs` | `forjar store diff/sync --apply` |
| Sandbox build | `sandbox_run.rs` | (internal — called by derivation executor) |

### Store Import Example

```bash
# Import a Rust program into the content-addressed store
forjar store-import cargo ripgrep --version 14.1.0

# Import a Docker image
forjar store-import docker alpine:3.18

# An import that fails exits 1 and names the provider and the cause.
# apt, nix, tofu, terraform and apr do not store anything yet: they always fail (#2543).

# List supported providers
forjar store-import --list-providers
```

### GC Example

```bash
# See what would be deleted (dry-run)
forjar store gc --dry-run

# Actually delete unreachable entries
forjar store gc

# Keep last 10 profile generations
forjar store gc --keep-generations 10
```

### Convert Example

```bash
# Analyze conversion opportunities
forjar convert --reproducible -f myconfig.yaml

# Apply conversion (backup + modify YAML + lock file)
forjar convert --reproducible --apply -f myconfig.yaml
```

## OCI Container Builds

Forjar can build OCI-compliant container images from resource definitions.

### Layer Strategy

Resources map to OCI layers via a tiered build plan:

| Tier | Strategy | Description |
|------|----------|-------------|
| 0 | `Packages` | System packages (apt, cargo, pip) |
| 1 | `Build` | Build commands (compile, install) |
| 2 | `Files` | Configuration files |
| 3 | `Derivation` | Store-path references |

### Runtime Layer Builder

`layer_builder.rs` creates actual OCI layer tarballs from in-memory resource definitions:

```rust
use forjar::core::store::layer_builder::{build_layer, LayerEntry};
use forjar::core::types::OciLayerConfig;

let entries = vec![
    LayerEntry::dir("etc/app/", 0o755),
    LayerEntry::file("etc/app/config.yaml", b"port: 8080\n", 0o644),
];
let (result, compressed_data) = build_layer(&entries, &OciLayerConfig::default()).unwrap();
// result.digest     — sha256 of compressed (OCI layer digest)
// result.diff_id    — sha256 of uncompressed (OCI DiffID)
// result.store_hash — blake3 of uncompressed (forjar store address)
```

Key properties:
- **Deterministic**: sorted entries, epoch mtime, uid/gid 0 — same inputs always produce identical digests
- **Order-independent**: lexicographic sort normalizes entry order regardless of input ordering
- **Dual-digest**: BLAKE3 for store addressing + SHA-256 for OCI compatibility
- **Compression**: gzip (default, widest compat), zstd (better ratio), or none

### OCI Layout

`forjar oci-pack` generates a spec-compliant [OCI Image Layout](https://github.com/opencontainers/image-spec/blob/main/image-layout.md):

```
output/
  oci-layout          # {"imageLayoutVersion": "1.0.0"}
  index.json          # OCI Image Index
  blobs/sha256/       # Content-addressed blobs
  manifest.json       # Docker-compat (for docker load)
```

### Image Assembly

`assemble_image()` combines layer building with OCI manifest generation:

```bash
forjar build -f forjar.yaml --resource my-image
```

This resolves the image resource, builds an `ImageBuildPlan`, creates layers
from file resources, and writes a complete OCI layout to `state/images/`:

```bash
cargo run --example image_assembler
# Layer 0: 4 files, 4096 -> 255 bytes (6% compressed)
# Layer 1: 4 files, 28160 -> 183 bytes (1% compressed)
# Manifest layers: 2, Config layers: 2
# Docker compat: tar -cf - -C output . | docker load
```

When `image:` is set on a resource, `build_plan_from_resource()` probes for
a local base image at `state/images/<base_ref>/`. Pre-pull with skopeo:

```bash
skopeo copy docker://ubuntu:22.04 oci:state/images/ubuntu_22.04
```

`extract_base_layers()` reads the OCI layout to extract layer descriptors,
diff_ids, history, and architecture from base images.

### Overlay Export

For sandbox-built images, `scan_overlay_upper()` converts overlayfs upper directories to OCI-compatible layer entries:

```rust
use forjar::core::store::overlay_export::{scan_overlay_upper, merge_overlay_entries};

let scan = scan_overlay_upper(upper_dir, strip_prefix).unwrap();
// scan.entries   — regular files/directories
// scan.whiteouts — WhiteoutEntry::FileDelete / OpaqueDir
let all_entries = merge_overlay_entries(&scan);
// all_entries includes both regular files and OCI whiteout markers
```

Whiteout detection:
- `.wh.<name>` files → `WhiteoutEntry::FileDelete` (file deleted from lower layer)
- `.wh..wh..opq` → `WhiteoutEntry::OpaqueDir` (directory fully replaced)

```bash
cargo run --example overlay_export
```

### Registry Push (OCI Distribution v1.1)

`forjar build --push` pushes images to OCI-compliant registries:

```bash
forjar build -f app.yaml --resource my-image --push
```

The push protocol follows OCI Distribution Spec v1.1:

1. **HEAD check** — `HEAD /v2/{name}/blobs/{digest}` to skip existing blobs
2. **Blob upload** — `POST /v2/{name}/blobs/uploads/` → `PUT ?digest=`
3. **Manifest push** — `PUT /v2/{name}/manifests/{tag}`

`--check-existing` (enabled by default) skips blobs that already exist
in the registry, making incremental pushes fast.

Every HTTP request in the push (blob upload, chunked PATCH/PUT, manifest
PUT) is now gated on its response status (`curl --fail-with-body`). As of
v1.6.0 a non-success status — `401`/`403` (auth), `404` (no such
repository), `413` (blob too large), or any `5xx` — **fails the push with a
non-zero exit and the registry's error body**. Earlier versions ignored the
status code and reported these failed pushes as successful, so an image that
never reached the registry could look as if it had been published. If a push
that used to "succeed" now errors, check your registry credentials,
repository name, and the printed HTTP detail.

## Container-Based Builds (Phase 9)

When `--sandbox` is passed to `forjar build`, the entire image build runs
inside an ephemeral Docker or Podman container:

```bash
forjar build -f app.yaml --resource my-image --sandbox
```

**Pipeline:**

1. **Detect runtime** — probe for `docker` or `podman` on PATH
2. **Start container** — `docker run -d --name forjar-build-<tag> <base> sleep 3600`
3. **Execute scripts** — `docker exec` runs each resource's apply script
4. **Extract changes** — `docker diff` lists added files (`A` entries)
5. **Copy files** — `docker cp` extracts each added file to a staging directory
6. **Overlay scan** — `scan_overlay_upper()` converts to OCI layer entries
7. **Assemble image** — `assemble_image()` creates the OCI layout
8. **Cleanup** — container is force-removed

This approach produces builds identical to `forjar apply` without modifying
the host. The container is destroyed after build regardless of success/failure.

```bash
cargo run --example container_build
```

Implementation: `src/core/store/container_build.rs`

## Convergence Testing

Convergence verification runs in isolated sandboxes:

```bash
forjar test convergence config.yaml
forjar test convergence config.yaml --pairs    # preservation matrix
forjar test convergence config.yaml --parallel 4
```

The 6-step convergence cycle: generate scripts → apply → verify state →
re-apply → verify idempotency → verify preservation.

## Infrastructure Mutation Testing

Mutate target system state to verify drift detection:

```bash
forjar test mutate config.yaml --sandbox pepita
forjar test mutate config.yaml --mutations 50
```

8 mutation operators: delete file, modify content, change permissions,
stop service, remove package, kill process, unmount filesystem,
corrupt config. Parallel sandbox execution for throughput.

## Key Invariants

- **I8**: All shell scripts validated via bashrs before execution
- **Purity monotonicity**: resource purity ≥ max(dependency purity)
- **Write-once store**: hash = identity, atomic creation via temp+rename
- **Closure determinism**: identical inputs → identical store hashes
- **Provenance tracking**: every entry records origin provider, ref, hash

## SQLite Query Engine (FJ-2001)

Forjar maintains a SQLite database (`state/state.db`) for sub-second queries
across all machines, resources, and events. The database uses WAL mode with
FTS5 full-text search.

```bash
# Search resources by keyword
forjar state-query "bash" --state-dir state

# Health dashboard across all machines
forjar state-query --health --state-dir state

# Drift detection (content_hash != live_hash)
forjar state-query --drift --state-dir state

# Change frequency analysis
forjar state-query --churn --state-dir state

# Timing statistics
forjar state-query "converged" --state-dir state --timing

# Git history fusion (RRF ranking)
forjar state-query "bash" --state-dir state -G

# Output formats: --json, --csv, --sql
forjar state-query "package" --type package --json
```

The database is auto-ingested from state files on first query.

## References

- Phase L Execution Spec: `docs/specifications/store/phase-l-execution.md`
- Store Specification Index: `docs/specifications/store/README.md`
