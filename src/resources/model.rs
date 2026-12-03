//! FJ-240: ML model resource handler.
//!
//! Manages ML model downloads, integrity verification, and cache management.
//! Uses BLAKE3 for content-addressed drift detection on model files.

use crate::core::shell_escape::sh_squote;
use crate::core::types::Resource;
use crate::resources::verdict;

/// Generate shell script to check if a model exists and matches checksum.
pub fn check_script(resource: &Resource) -> String {
    let name = resource.name.as_deref().unwrap_or("unknown");
    let path = resource.path.as_deref().unwrap_or("/dev/null");
    let state = resource.state.as_deref().unwrap_or("present");
    let p = sh_squote(path);

    match state {
        // INVERTED: `absent` converges when the file is gone.
        "absent" => verdict::single(
            &format!("! [ -f {p} ]"),
            &format!("absent:{name}"),
            &format!("exists:{name}"),
        ),
        _ => {
            if let Some(ref checksum) = resource.checksum {
                let cs = sh_squote(checksum);
                // A checksum mismatch is divergence, not a pass — this is the
                // case where reporting `ok` is most dangerous, because the file
                // exists and looks fine.
                verdict::check_script_from(&[format!(
                    "if [ -f {p} ]; then\n  HASH=$(b3sum {p} 2>/dev/null | cut -d' ' -f1 || echo 'NOHASH')\n  if [ \"$HASH\" = {cs} ]; then\n    echo {}\n  else\n    echo {}; __fj_diverged=1\n  fi\nelse\n  echo {}; __fj_diverged=1\nfi",
                    sh_squote(&format!("match:{name}")),
                    sh_squote(&format!("mismatch:{name}")),
                    sh_squote(&format!("missing:{name}"))
                )])
            } else {
                verdict::single(
                    &format!("[ -f {p} ]"),
                    &format!("exists:{name}"),
                    &format!("missing:{name}"),
                )
            }
        }
    }
}

/// Quote a path that may start with `~/`. The shell expands `~` only unquoted,
/// so `sh_squote("~/.cache/apr")` made a directory literally named `~` (#1441).
/// The leading `~/` becomes `"$HOME"/` and the rest is quoted.
fn home_squote(path: &str) -> String {
    match path.strip_prefix("~/") {
        Some(rest) => format!("\"$HOME\"/{}", sh_squote(rest)),
        None => sh_squote(path),
    }
}

/// Generate the download command fragment based on source type.
fn download_command(source: &str, path: &str, cache_dir: &str) -> String {
    let p = sh_squote(path);
    let s = sh_squote(source);
    let cd = home_squote(cache_dir);
    if source.starts_with("http://") || source.starts_with("https://") {
        format!("curl -fSL -o {p} {s}\n")
    } else if source.starts_with('/') || source.starts_with("./") || source.starts_with("~/") {
        // Local path copy; in containers the source may not exist if it's a
        // placeholder path — create a stub file so dependent resources can proceed.
        // The NOTICE message embeds the source as a quoted literal too.
        let notice = sh_squote(&format!("NOTICE: source {source} not found, creating stub"));
        // #1442: a `~/` source expands under $HOME, so an existing file is copied.
        let hs = home_squote(source);
        format!("if [ -f {hs} ]; then cp {hs} {p}; else echo {notice}; touch {p}; fi\n")
    } else if source.contains('/') {
        // HuggingFace repo ID — use apr pull with fallback to huggingface-cli
        format!(
            "if command -v apr >/dev/null 2>&1; then\n\
             \x20 APR_OUT=$(apr pull {s} 2>&1)\n\
             \x20 CACHED=$(echo \"$APR_OUT\" | sed 's/\\x1b\\[[0-9;]*m//g' | grep 'Path:' | head -1 | sed 's/.*Path: *//')\n\
             \x20 if [ -n \"$CACHED\" ] && [ -f \"$CACHED\" ]; then\n\
             \x20   ln -sf \"$CACHED\" {p}\n\
             \x20 else\n\
             \x20   echo \"ERROR: apr pull did not return a valid cached path\" >&2\n\
             \x20   echo \"apr output: $APR_OUT\" >&2\n\
             \x20   exit 1\n\
             \x20 fi\n\
             elif command -v huggingface-cli >/dev/null 2>&1; then\n\
             \x20 huggingface-cli download {s} --local-dir {cd}\n\
             else\n\
             \x20 echo 'ERROR: no download tool available (need apr or huggingface-cli)' >&2; exit 1\n\
             fi\n"
        )
    } else {
        format!("cp {s} {p}\n")
    }
}

/// Generate shell script to download/remove a model.
pub fn apply_script(resource: &Resource) -> String {
    let name = resource.name.as_deref().unwrap_or("unknown");
    let path = resource.path.as_deref().unwrap_or("/dev/null");
    let state = resource.state.as_deref().unwrap_or("present");
    let source = resource.source.as_deref().unwrap_or("");
    let cache_dir = resource.cache_dir.as_deref().unwrap_or("~/.cache/apr");

    let p = sh_squote(path);

    match state {
        "absent" => format!(
            "set -euo pipefail\nrm -f {p}\necho {}",
            sh_squote(&format!("removed:{name}"))
        ),
        _ => {
            let mut script = String::from("set -euo pipefail\n");
            script.push_str("export PATH=\"$HOME/.cargo/bin:$PATH\"\n");
            script.push_str(&format!("mkdir -p {}\n", home_squote(cache_dir)));

            if let Some(parent) = std::path::Path::new(path).parent() {
                if let Some(pp) = parent.to_str() {
                    if !pp.is_empty() {
                        script.push_str(&format!("mkdir -p {}\n", sh_squote(pp)));
                    }
                }
            }

            script.push_str(&download_command(source, path, cache_dir));

            if let Some(ref checksum) = resource.checksum {
                let cs = sh_squote(checksum);
                let mismatch = sh_squote(&format!("CHECKSUM MISMATCH: expected {checksum} got "));
                script.push_str(&format!(
                    "HASH=$(b3sum {p} | cut -d' ' -f1)\n\
                     if [ \"$HASH\" != {cs} ]; then\n\
                       echo {mismatch}$HASH >&2\n\
                       rm -f {p}\n\
                       exit 1\n\
                     fi\n"
                ));
            }

            if let Some(ref owner) = resource.owner {
                script.push_str(&format!("chown {} {p}\n", sh_squote(owner)));
            }

            script.push_str(&format!(
                "echo {}",
                sh_squote(&format!("downloaded:{name}"))
            ));
            script
        }
    }
}

/// Generate shell to query model state (for BLAKE3 hashing).
pub fn state_query_script(resource: &Resource) -> String {
    let name = resource.name.as_deref().unwrap_or("unknown");
    let path = resource.path.as_deref().unwrap_or("/dev/null");
    let p = sh_squote(path);
    let model_label = sh_squote(&format!("model={name}"));
    format!(
        "if [ -f {p} ]; then\n  SIZE=$(stat -c%s {p} 2>/dev/null || stat -f%z {p})\n  HASH=$(b3sum {p} 2>/dev/null | cut -d' ' -f1 || echo 'NOHASH')\n  echo {model_label}\":size=$SIZE:hash=$HASH\"\nelse\n  echo {}\nfi",
        sh_squote(&format!("model=MISSING:{name}"))
    )
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_cache_home {
    use super::*;
    use crate::core::types::{MachineTarget, ResourceType};

    /// #1441: the default cache dir is created under $HOME, not as a literal `~`.
    #[test]
    fn model_default_cache_dir_expands_home() {
        let r = Resource {
            resource_type: ResourceType::Model,
            machine: MachineTarget::Single("m1".to_string()),
            name: Some("m".to_string()),
            path: Some("/models/m.gguf".to_string()),
            source: Some("https://example.com/m.gguf".to_string()),
            ..Default::default()
        };
        let script = apply_script(&r);
        assert!(
            script.contains("mkdir -p \"$HOME\"/'.cache/apr'"),
            "{script}"
        );
        assert!(!script.contains("'~/.cache/apr'"), "{script}");
    }
}

#[cfg(test)]
mod tests_tilde_source {
    use super::*;
    use crate::core::types::{MachineTarget, ResourceType};
    #[test]
    fn model_tilde_source_is_expanded() {
        let r = Resource {
            resource_type: ResourceType::Model,
            machine: MachineTarget::Single("m1".to_string()),
            name: Some("m".to_string()),
            path: Some("/models/m.bin".to_string()),
            source: Some("~/m.bin".to_string()),
            ..Default::default()
        };
        let script = apply_script(&r);
        assert!(script.contains("[ -f \"$HOME\"/'m.bin' ]"), "{script}");
    }
}
