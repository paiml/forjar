//! FJ-1333–FJ-1336: Universal provider import interface.
//!
//! Any external tool can seed the forjar store. Each provider shells out to its
//! native CLI, captures outputs, BLAKE3-hashes them, and stores the result.
//! After import, all store entries are identical — provider-agnostic.

use crate::core::shell_escape::sh_squote;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Supported import providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportProvider {
    /// Debian/Ubuntu apt package manager.
    Apt,
    /// Rust cargo package manager.
    Cargo,
    /// Python uv package installer.
    Uv,
    /// Nix flake-based builds.
    Nix,
    /// Docker container images.
    Docker,
    /// OpenTofu infrastructure outputs.
    Tofu,
    /// Terraform infrastructure outputs.
    Terraform,
    /// Apr model registry.
    Apr,
}

/// Configuration for a provider import operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportConfig {
    /// Which provider to use
    pub provider: ImportProvider,

    /// Package/image/reference to import
    pub reference: String,

    /// Optional version pin
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,

    /// Target architecture (e.g., "x86_64")
    #[serde(default = "default_arch")]
    pub arch: String,

    /// Extra provider-specific options
    #[serde(default)]
    pub options: BTreeMap<String, String>,
}

fn default_arch() -> String {
    "x86_64".to_string()
}

/// Result of a provider import operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportResult {
    /// Store hash of the imported artifact
    pub store_hash: String,

    /// Store path where the artifact was placed
    pub store_path: String,

    /// Number of files captured
    pub file_count: u64,

    /// Total size in bytes
    pub total_size: u64,

    /// Provider that produced this import
    pub provider: ImportProvider,

    /// Upstream reference for provenance
    pub origin_ref: String,

    /// The CLI command that was invoked
    pub cli_command: String,
}

/// `text` as one word for the shell. What needs no quotes gets none, so ordinary names stay as
/// they are typed.
fn shell_word(text: &str) -> String {
    let bare = |c: char| c.is_ascii_alphanumeric() || "._-/=:@,+#".contains(c);
    if !text.is_empty() && !text.starts_with('#') && text.chars().all(bare) {
        return text.to_string();
    }
    sh_squote(text)
}

/// The reference and, after `sep`, the version, as one word for the shell.
fn versioned_word(config: &ImportConfig, sep: &str) -> String {
    match &config.version {
        Some(v) => shell_word(&format!("{}{sep}{v}", config.reference)),
        None => shell_word(&config.reference),
    }
}

/// Generate the CLI command for a provider import. The reference and the version are data: each
/// is one word in the command, whatever it holds.
pub fn import_command(config: &ImportConfig) -> String {
    let name = shell_word(&config.reference);
    match config.provider {
        ImportProvider::Apt => format!(
            concat!(
                r#"mkdir -p "$STAGING/partial" && printf "Dir::Cache::archives \"%s\";\n" "#,
                r#""$(cd "$STAGING" && pwd | sed "s/\\\\/\\\\\\\\/g; s/\"/\\\\\"/g")" "#,
                r#"> "$STAGING.apt.conf" && {{ apt-get install -y --download-only -c "$STAGING.apt.conf" -- {} "#,
                r#"&& rm -f "$STAGING.apt.conf" "$STAGING/lock" && find "$STAGING/partial" -delete; }} "#,
                r#"|| {{ rm -f "$STAGING.apt.conf"; false; }}"#,
            ),
            versioned_word(config, "=")
        ),
        ImportProvider::Cargo => {
            let ver = config
                .version
                .as_deref()
                .map_or(String::new(), |v| format!(" --version {}", shell_word(v)));
            format!("cargo install{ver} --root $STAGING {name}")
        }
        ImportProvider::Uv => format!(
            "uv pip install --target $STAGING {}",
            versioned_word(config, "==")
        ),
        ImportProvider::Nix => format!(
            concat!(
                r#"( set -o pipefail; nix build --print-out-paths --no-link -- {} "#,
                r#"| while IFS= read -r out || [ -n "$out" ]; do [ -n "$out" ] || continue; "#,
                r#"src="$out"; [ -d "$out" ] && src="$out/."; "#,
                r#"cp -a -- "$src" "$STAGING/" && chmod -R u+w "$STAGING" || exit 1; done )"#,
            ),
            name
        ),
        // Remove the container this import creates, success or failure (#621:
        // an unremoved `Created` container leaked on every call). `pipefail`
        // in the subshell makes `rc` the export's status: without it `rc` is
        // tar's, and tar exits 0 on a stream cut at a block boundary, so a
        // failed export would stage a partial rootfs as a success.
        ImportProvider::Docker => format!(
            "cid=$(docker create {}) && {{ (set -o pipefail; docker export \"$cid\" | tar -x -C \"$STAGING\"); rc=$?; docker rm \"$cid\" >/dev/null; exit $rc; }}",
            versioned_word(config, ":")
        ),
        ImportProvider::Tofu => {
            format!("tofu -chdir={name} output -json > \"$STAGING/outputs.json\"")
        }
        ImportProvider::Terraform => {
            format!("terraform -chdir={name} output -json > \"$STAGING/outputs.json\"")
        }
        ImportProvider::Apr => format!(
            concat!(
                r#"apr_out=$(apr pull {}) && esc=$(printf "\033") && {{ "#,
                r#"cached=$(printf "%s\n" "$apr_out" | sed -n "/Path:/{{ s/${{esc}}\[[0-9;]*[A-Za-z]//g; "#,
                r#"s/^[^:]*Path:[[:space:]]*//; s/[[:space:]]*\$//; p; }}" | head -n 1) "#,
                r#"&& [ -n "$cached" ] && [ -e "$cached" ] "#,
                r#"|| {{ printf "apr pull did not report a cached model path\n" >&2; false; }}; }} "#,
                r#"&& cp -RL -- "$cached" "$STAGING/" && chmod -R u+w "$STAGING""#,
            ),
            name
        ),
    }
}

/// Generate the upstream reference string for provenance metadata.
pub fn origin_ref_string(config: &ImportConfig) -> String {
    let ver = config
        .version
        .as_deref()
        .map_or(String::new(), |v| format!("@{v}"));
    match config.provider {
        ImportProvider::Apt => format!("apt:{}{ver}", config.reference),
        ImportProvider::Cargo => format!("cargo:{}{ver}", config.reference),
        ImportProvider::Uv => format!("uv:{}{ver}", config.reference),
        ImportProvider::Nix => config.reference.clone(),
        ImportProvider::Docker => format!("docker:{}{ver}", config.reference),
        ImportProvider::Tofu => format!("tofu:{}", config.reference),
        ImportProvider::Terraform => format!("terraform:{}", config.reference),
        ImportProvider::Apr => format!("apr:{}{ver}", config.reference),
    }
}

/// Why `text` cannot be a reference or a version, if so. A provider would read a leading `-` as
/// an option, and quotes do not help against that. Control characters are refused and not left
/// out, because a `-` behind one would then come first.
fn not_a_name(text: &str) -> Option<String> {
    if text.starts_with('-') {
        return Some("import reference and version cannot begin with '-'".to_string());
    }
    let control = text.chars().any(char::is_control);
    control.then(|| "import reference and version cannot hold control characters".to_string())
}

/// Validate an import configuration.
pub fn validate_import(config: &ImportConfig) -> Vec<String> {
    let mut errors = Vec::new();

    if config.reference.is_empty() {
        errors.push("import reference cannot be empty".to_string());
    }
    if config.arch.is_empty() {
        errors.push("arch cannot be empty".to_string());
    }

    let version = config.version.as_deref().unwrap_or_default();
    errors.extend(
        [config.reference.as_str(), version]
            .into_iter()
            .filter_map(not_a_name),
    );

    // Provider-specific validation
    match config.provider {
        ImportProvider::Nix => {
            if !config.reference.contains('#') && !config.reference.starts_with("nixpkgs") {
                errors.push(
                    "nix reference should be in flake format (e.g., nixpkgs#ripgrep)".to_string(),
                );
            }
        }
        ImportProvider::Docker => {
            if config.reference.contains(' ') {
                errors.push("docker image name cannot contain spaces".to_string());
            }
        }
        _ => {}
    }

    errors
}

/// Parse import config from YAML.
pub fn parse_import_config(yaml: &str) -> Result<ImportConfig, String> {
    serde_yaml_ng::from_str(yaml).map_err(|e| format!("invalid import config: {e}"))
}

/// Map provider to its output capture method description.
pub fn capture_method(provider: ImportProvider) -> &'static str {
    match provider {
        ImportProvider::Apt => "package files via dpkg manifest",
        ImportProvider::Cargo => "binary output in $CARGO_HOME/bin/",
        ImportProvider::Uv => "virtualenv contents",
        ImportProvider::Nix => "output tree in /nix/store/",
        ImportProvider::Docker => "filesystem snapshot from container export",
        ImportProvider::Tofu => "state outputs as YAML",
        ImportProvider::Terraform => "state outputs as YAML",
        ImportProvider::Apr => "model artifacts (gguf, safetensors)",
    }
}

/// List all supported providers.
pub fn all_providers() -> Vec<ImportProvider> {
    vec![
        ImportProvider::Apt,
        ImportProvider::Cargo,
        ImportProvider::Uv,
        ImportProvider::Nix,
        ImportProvider::Docker,
        ImportProvider::Tofu,
        ImportProvider::Terraform,
        ImportProvider::Apr,
    ]
}
