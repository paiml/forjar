//! FJ-1359: Provider execution bridge.
//!
//! Bridges `provider::import_command()` → `transport::exec_script()` with
//! staging directory lifecycle, BLAKE3 hashing, and atomic store placement.

use super::content;
use super::meta::{write_meta, Addressing, Provenance, StoreMeta, SCHEMA_VERSION};
use super::provider::{
    import_command, origin_ref_string, validate_import, ImportConfig, ImportResult,
};
use crate::core::purifier;
use crate::core::types::Machine;
use crate::transport;
use crate::tripwire::hasher::composite_hash;
use std::path::{Path, PathBuf};

/// Context for provider execution.
pub struct ExecutionContext {
    /// Root store directory (e.g., /var/lib/forjar/store)
    pub store_dir: PathBuf,
    /// Base name of the staging folders; each import adds its own ending (see [`execute_import`])
    pub staging_dir: PathBuf,
    /// Target machine for transport layer
    pub machine: Machine,
    /// Optional timeout for script execution (seconds)
    pub timeout_secs: Option<u64>,
}

/// Execute a provider import: generate CLI, validate, execute, hash, store.
///
/// Every import works in a staging folder of its own beside `ctx.staging_dir`, so what one leaves
/// behind, or writes at the same time, never gets into another.
///
/// Steps:
/// 1. Create the staging folder
/// 2. Validate import config
/// 3. Generate CLI command via `provider::import_command()`
/// 4. Validate script via `purifier::validate_script()` (I8 invariant)
/// 5. Execute via `transport::exec_script_timeout()`
/// 6. Hash staging output via composite hash
/// 7. Atomic move staging → store/<hash>
/// 8. Write meta.yaml with provenance
/// 9. Remove the staging folder, also after a failure
pub fn execute_import(
    config: &ImportConfig,
    ctx: &ExecutionContext,
) -> Result<ImportResult, String> {
    let staging = create_staging(&ctx.staging_dir).map_err(|e| {
        format!(
            "cannot create a staging dir {}-*: {e}",
            ctx.staging_dir.display()
        )
    })?;
    let made = folder_id(&staging);
    let result = import_through(config, ctx, &staging);
    remove_staging(&staging, made);
    result
}

/// Steps 2 to 8 of [`execute_import`], in the given staging folder.
fn import_through(
    config: &ImportConfig,
    ctx: &ExecutionContext,
    staging: &Path,
) -> Result<ImportResult, String> {
    let errors = validate_import(config);
    if !errors.is_empty() {
        return Err(format!("import validation failed: {}", errors.join("; ")));
    }

    let cli_command = import_command(config);

    // I8 validation gate
    let staging_script = build_staging_script(&cli_command, staging);
    purifier::validate_script(&staging_script)
        .map_err(|e| format!("I8 validation failed for import script: {e}"))?;

    let output = transport::exec_script_timeout(&ctx.machine, &staging_script, ctx.timeout_secs)
        .map_err(|e| format!("provider import execution failed: {e}"))?;

    if !output.success() {
        return Err(format!(
            "provider import returned exit code {}: {}",
            output.exit_code,
            output.stderr.trim()
        ));
    }

    // Step 6: Hash staging directory
    let store_hash = hash_staging_dir(staging)?;

    // Step 7: Atomic move to store
    let hash_bare = store_hash.strip_prefix("blake3:").unwrap_or(&store_hash);
    let store_entry = ctx.store_dir.join(hash_bare);
    let content_dir = store_entry.join("content");
    place_in_store(staging, &content_dir, &store_hash)?;

    // Step 8: Write meta.yaml. GH-236: the digest of the bytes that actually
    // landed is recorded here, computed AFTER the atomic move. `store_hash`
    // above is an ADDRESS derived from the staging tree with a different hash
    // function; recording it as if it were the content digest is precisely the
    // confusion this field exists to end.
    let (file_count, total_size) = dir_stats(&content_dir);
    let origin_ref = origin_ref_string(config);
    let output_hash = content::content_hash(&content_dir)?;

    if !store_entry.join("meta.yaml").exists() {
        write_import_meta(&store_entry, config, &store_hash, &origin_ref, &output_hash)?;
    }

    Ok(ImportResult {
        store_hash,
        store_path: store_entry.display().to_string(),
        file_count,
        total_size,
        provider: config.provider,
        origin_ref,
        cli_command,
    })
}

/// Build the staging-wrapped import script.
///
/// Sets `$STAGING` to the staging directory so providers like cargo/uv
/// can use it as their output target.
pub fn build_staging_script(cli_command: &str, staging_dir: &Path) -> String {
    format!(
        "export STAGING='{}'\nmkdir -p \"$STAGING\"\n{cli_command}",
        staging_dir.display()
    )
}

/// Hash a staging directory tree (BLAKE3 composite) for store path derivation.
pub fn hash_staging_dir(dir: &Path) -> Result<String, String> {
    let mut components = Vec::new();

    collect_file_hashes(dir, dir, &mut components)?;

    if components.is_empty() {
        return Err("staging directory is empty — nothing to hash".to_string());
    }

    components.sort();
    let refs: Vec<&str> = components.iter().map(|s| s.as_str()).collect();
    Ok(composite_hash(&refs))
}

/// Recursively collect (relative_path + content_hash) components.
fn collect_file_hashes(
    base: &Path,
    dir: &Path,
    components: &mut Vec<String>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("read dir {}: {e}", dir.display()))?;

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_file_hashes(base, &path, components)?;
        } else if path.is_file() {
            let content =
                std::fs::read(&path).map_err(|e| format!("read file {}: {e}", path.display()))?;
            let hash = blake3::hash(&content);
            let rel = path
                .strip_prefix(base)
                .unwrap_or(&path)
                .display()
                .to_string();
            components.push(format!("{rel}:{}", hash.to_hex()));
        }
    }
    Ok(())
}

/// Write meta.yaml for a newly imported store entry.
fn write_import_meta(
    store_entry: &Path,
    config: &ImportConfig,
    store_hash: &str,
    origin_ref: &str,
    output_hash: &str,
) -> Result<(), String> {
    use crate::tripwire::eventlog::now_iso8601;

    let provider_str = format!("{:?}", config.provider).to_lowercase();
    let meta = StoreMeta {
        schema: SCHEMA_VERSION.to_string(),
        store_hash: store_hash.to_string(),
        recipe_hash: format!("import:{provider_str}"),
        input_hashes: vec![origin_ref.to_string()],
        arch: config.arch.clone(),
        provider: provider_str.clone(),
        created_at: now_iso8601(),
        generator: format!("forjar {}", env!("CARGO_PKG_VERSION")),
        references: Vec::new(),
        provenance: Some(Provenance {
            origin_provider: provider_str,
            origin_ref: Some(origin_ref.to_string()),
            origin_hash: Some(store_hash.to_string()),
            derived_from: None,
            derivation_depth: 0,
        }),
        output_hash: Some(output_hash.to_string()),
        // The import path hashes what it staged, so this entry's address IS a
        // content address — unlike a derivation entry, whose address is its
        // recipe. GH-236: recording which one it is stops every downstream
        // verifier from having to guess.
        addressing: Addressing::Content,
    };

    write_meta(store_entry, &meta)
}

/// Atomic move: rename staging → store content dir.
///
/// When `staging` and `target` are on different filesystems (`EXDEV`), copies
/// `staging` into a unique sibling directory inside `target`'s parent (on the
/// store's filesystem), atomically renames that sibling into `target`, and
/// removes only the original `staging` directory.
pub fn atomic_move_to_store(staging: &Path, target: &Path) -> Result<(), String> {
    atomic_move_to_store_with(staging, target, |from, to| std::fs::rename(from, to))
}

pub(super) fn atomic_move_to_store_with(
    staging: &Path,
    target: &Path,
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create store entry dir {}: {e}", parent.display()))?;
    }
    match rename(staging, target) {
        Ok(()) => Ok(()),
        Err(e) if is_cross_device(&e) => move_across_devices(staging, target, rename),
        Err(e) => Err(format!(
            "atomic move {} → {}: {e}",
            staging.display(),
            target.display()
        )),
    }
}

fn is_cross_device(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::CrossesDevices || err.raw_os_error() == Some(18)
}

/// Cross-filesystem fallback: copy into a sibling temp dir on the store's
/// filesystem, atomically rename into `target`, then remove only `staging`.
fn move_across_devices(
    staging: &Path,
    target: &Path,
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let made = folder_id(staging);
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let sibling = create_sibling_temp(parent)
        .map_err(|e| format!("create store staging dir in {}: {e}", parent.display()))?;
    let sibling_id = folder_id(&sibling);

    if let Err(e) = copy_dir_contents(staging, &sibling) {
        remove_staging(&sibling, sibling_id);
        return Err(format!(
            "cross-device copy {} → {}: {e}",
            staging.display(),
            target.display()
        ));
    }

    if let Err(e) = rename(&sibling, target) {
        remove_staging(&sibling, sibling_id);
        return Err(format!(
            "atomic move {} → {}: {e}",
            staging.display(),
            target.display()
        ));
    }

    remove_staging(staging, made);
    Ok(())
}

/// Create a unique temporary directory inside `parent` (same filesystem as the store).
fn create_sibling_temp(parent: &Path) -> std::io::Result<PathBuf> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let sibling = parent.join(format!(".forjar-move-{}-{nanos}-{seq}", std::process::id()));
    std::fs::create_dir(&sibling)?;
    Ok(sibling)
}

/// Recursively copy `src`'s entries into existing directory `dst`, preserving
/// file contents, permissions, symlinks, and empty directories.
fn copy_dir_contents(src: &Path, dst: &Path) -> std::io::Result<()> {
    let src_meta = std::fs::symlink_metadata(src)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let child_dst = dst.join(entry.file_name());
        copy_entry(&entry.path(), &child_dst)?;
    }
    std::fs::set_permissions(dst, src_meta.permissions())?;
    Ok(())
}

fn copy_entry(src: &Path, dst: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(src)?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        let link_target = std::fs::read_link(src)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&link_target, dst)?;
        #[cfg(not(unix))]
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "symlinks not supported on this platform",
        ));
        Ok(())
    } else if ft.is_dir() {
        std::fs::create_dir(dst)?;
        copy_dir_contents(src, dst)
    } else if ft.is_file() {
        std::fs::copy(src, dst)?;
        std::fs::set_permissions(dst, meta.permissions())?;
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!("unsupported file type at {}", src.display()),
        ))
    }
}

/// Move the staged tree to its address. The address comes from the content, so an entry that is
/// there already with the same content is this import, done before: it stays as it is.
fn place_in_store(staging: &Path, content_dir: &Path, store_hash: &str) -> Result<(), String> {
    if !content_dir.exists() {
        return atomic_move_to_store(staging, content_dir);
    }
    if hash_staging_dir(content_dir).as_deref() == Ok(store_hash) {
        return Ok(());
    }
    Err(format!(
        "store entry {} exists and its content does not match its address",
        content_dir.display()
    ))
}

/// Create a staging folder that no other import has: `<base>-<process id>-<nanoseconds>`.
/// `create_dir` fails when the name is taken, so an old folder is never used again.
fn create_staging(base: &Path) -> std::io::Result<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut name = base.as_os_str().to_owned();
    name.push(format!("-{}-{nanos}", std::process::id()));
    let staging = PathBuf::from(name);
    if let Some(parent) = staging.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::create_dir(&staging)?;
    Ok(staging)
}

/// Device and inode of the folder at `path`; `None` when there is none, or a link in its place.
pub(super) fn folder_id(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = path.symlink_metadata().ok().filter(|m| m.is_dir())?;
    Some((meta.dev(), meta.ino()))
}

/// Remove the staging folder of an import, but only the very folder it made. After the move to
/// the store the name is free, and what somebody else puts there is not ours.
/// A provider may leave folders without write permission; they get it back first.
pub(super) fn remove_staging(staging: &Path, made: Option<(u64, u64)>) {
    if made.is_none() || folder_id(staging) != made || std::fs::remove_dir_all(staging).is_ok() {
        return;
    }
    make_folders_writable(staging);
    if let Err(e) = std::fs::remove_dir_all(staging) {
        eprintln!("warning: staging dir {} stays: {e}", staging.display());
    }
}

/// Give the owner full access to `dir` and every folder below it. Links are not followed,
/// neither below `dir` nor when `dir` itself is one.
fn make_folders_writable(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return;
    }
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        make_folders_writable(&entry.path());
    }
}

/// Count files and total bytes in a directory.
pub fn dir_stats(dir: &Path) -> (u64, u64) {
    let mut count = 0u64;
    let mut size = 0u64;
    if let Ok(entries) = walkdir(dir) {
        for (_, file_size) in entries {
            count += 1;
            size += file_size;
        }
    }
    (count, size)
}

/// Walk directory recursively, returning (path, size) pairs for files.
pub fn walkdir(dir: &Path) -> Result<Vec<(PathBuf, u64)>, String> {
    let mut results = Vec::new();
    walkdir_inner(dir, &mut results)?;
    Ok(results)
}

fn walkdir_inner(dir: &Path, results: &mut Vec<(PathBuf, u64)>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("read dir {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walkdir_inner(&path, results)?;
        } else if path.is_file() {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            results.push((path, size));
        }
    }
    Ok(())
}
