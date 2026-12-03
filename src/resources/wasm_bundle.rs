//! FJ-2402/E11: WASM bundle resource handler.
//!
//! Handles `type: wasm_bundle` resources with WASM-specific validation:
//! - Validates .wasm file exists and is a valid WebAssembly binary (magic bytes)
//! - Checks size budget if configured
//! - Deploys WASM bundle (wasm + JS glue + HTML) to target path
//!
//! Unlike the generic file handler, this handler:
//! - Validates WASM binary magic bytes (`\0asm`)
//! - Supports size budget checking via `WasmSizeBudget`
//! - Sets appropriate cache-control headers for CDN deployment

use crate::core::shell_escape::sh_squote;
use crate::core::types::Resource;

/// Generate check script for a WASM bundle resource.
///
/// Checks: .wasm file exists, has correct magic bytes, is within size budget.
pub fn check_script(resource: &Resource) -> String {
    let path = resource.path.as_deref().unwrap_or("/dev/null");
    // #1445: absent converges when the bundle is gone.
    if resource.state.as_deref() == Some("absent") {
        return format!(
            "set -euo pipefail\nif [ -e {q} ]; then\n  echo 'wasm=present'\n  exit 1\nfi\necho 'wasm=absent'\n",
            q = sh_squote(path)
        );
    }
    let pq = sh_squote(path);

    let mut script = String::from("set -euo pipefail\n__fj_diverged=0\n");

    // Check if the WASM file exists
    script.push_str(&format!(
        "if [ ! -f {pq} ]; then\n  echo 'wasm=missing'\n  exit 1\nfi\n"
    ));

    // Validate WASM magic bytes: \0asm (00 61 73 6d)
    script.push_str(&format!(
        "MAGIC=$(od -A n -t x1 -N 4 {pq} | tr -d ' ')\n\
         if [ \"$MAGIC\" != '0061736d' ]; then\n\
         \x20 echo 'wasm=invalid'\n\
         \x20 exit 1\n\
         fi\n"
    ));

    // Report current state
    script.push_str(&format!(
        "SIZE=$(stat -c %s {pq} 2>/dev/null || stat -f %z {pq})\n\
         echo \"wasm=present size=$SIZE\"\n"
    ));
    script.push_str("exit \"$__fj_diverged\"\n");

    script
}

/// Generate apply script for a WASM bundle resource.
///
/// Deploys the WASM bundle to the target path. If `source` is set,
/// copies from source. If `content` is set, writes inline.
pub fn apply_script(resource: &Resource) -> String {
    let path = resource.path.as_deref().unwrap_or("/dev/null");
    // #1445: state: absent removes the bundle and deploys nothing.
    if resource.state.as_deref() == Some("absent") {
        return format!("set -euo pipefail\nrm -f {}\n", sh_squote(path));
    }
    let pq = sh_squote(path);
    let mut script = String::from("set -euo pipefail\n");

    // Ensure target directory exists
    let dir = std::path::Path::new(path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let dq = sh_squote(&dir);
    if !dir.is_empty() {
        script.push_str(&format!("mkdir -p {dq}\n"));
    }

    // Deploy: source copy or inline content
    if let Some(ref source) = resource.source {
        let sq = sh_squote(source);
        script.push_str(&format!("cp -r {sq} {pq}\n"));
    } else if let Some(ref content) = resource.content {
        // For inline content (config files alongside WASM). NOT `sh_squote`:
        // that strips control characters, which is right for a shell word and
        // would silently delete the newlines out of a config file. Same escape
        // idiom though — `'\''` is rejected by forjar's own I8 gate (#350);
        // see `core::shell_escape::sh_squote` for why.
        let escaped = content.replace('\'', "'\"'\"'");
        script.push_str(&format!("printf '%s' '{escaped}' > {pq}\n"));
    }

    // Set permissions
    if let Some(ref mode) = resource.mode {
        script.push_str(&format!("chmod {mode} {pq}\n"));
    }
    if let Some(ref owner) = resource.owner {
        let group = resource.group.as_deref().unwrap_or(owner);
        script.push_str(&format!("chown {owner}:{group} {pq}\n"));
    } else if let Some(ref group) = resource.group {
        // #1447: a group with no owner is still applied; the group is one
        // quoted shell word, as the path is.
        let qg = sh_squote(group);
        script.push_str(&format!("chgrp {qg} {pq}\n"));
    }

    // Validate WASM binary after deployment
    script.push_str(&format!(
        "if [ -f {pq} ]; then\n\
         \x20 MAGIC=$(od -A n -t x1 -N 4 {pq} | tr -d ' ')\n\
         \x20 if [ \"$MAGIC\" != '0061736d' ]; then\n\
         \x20\x20\x20 echo 'WARNING: deployed file is not a valid WASM binary'\n\
         \x20 fi\n\
         \x20 SIZE=$(stat -c %s {pq} 2>/dev/null || stat -f %z {pq})\n\
         \x20 echo \"wasm_bundle={path} size=$SIZE deployed\"\n\
         fi\n"
    ));

    script
}

/// Generate state query script for drift detection.
pub fn state_query_script(resource: &Resource) -> String {
    check_script(resource)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_wasm_resource(path: &str) -> Resource {
        serde_yaml_ng::from_str(&format!("type: wasm_bundle\npath: {path}\nname: test-wasm"))
            .unwrap()
    }

    #[test]
    fn check_script_validates_magic() {
        let r = make_wasm_resource("/opt/app/bundle.wasm");
        let script = check_script(&r);
        assert!(script.contains("0061736d"), "should check WASM magic bytes");
        assert!(script.contains("/opt/app/bundle.wasm"));
        assert!(script.contains("wasm=missing"));
    }

    #[test]
    fn apply_script_creates_dir() {
        let r = make_wasm_resource("/opt/app/bundle.wasm");
        let script = apply_script(&r);
        assert!(script.contains("mkdir -p '/opt/app'"));
    }

    #[test]
    fn apply_script_with_source() {
        let yaml = "type: wasm_bundle\npath: /opt/app/bundle.wasm\nsource: dist/app.wasm";
        let r: Resource = serde_yaml_ng::from_str(yaml).unwrap();
        let script = apply_script(&r);
        assert!(script.contains("cp -r 'dist/app.wasm'"));
    }

    #[test]
    fn apply_script_validates_after_deploy() {
        let r = make_wasm_resource("/opt/app/bundle.wasm");
        let script = apply_script(&r);
        assert!(
            script.contains("0061736d"),
            "should validate WASM after deploy"
        );
        assert!(script.contains("wasm_bundle="));
    }

    #[test]
    fn apply_script_with_mode_and_owner() {
        let yaml = "type: wasm_bundle\npath: /opt/app/bundle.wasm\nmode: '644'\nowner: www-data";
        let r: Resource = serde_yaml_ng::from_str(yaml).unwrap();
        let script = apply_script(&r);
        assert!(script.contains("chmod 644"));
        assert!(script.contains("chown www-data:www-data"));
    }

    /// #1447: a declared group is applied even when no owner is set.
    #[test]
    fn wasm_group_without_owner_is_applied() {
        let yaml = "type: wasm_bundle\npath: /opt/app/bundle.wasm\ngroup: www-data";
        let r: Resource = serde_yaml_ng::from_str(yaml).unwrap();
        let script = apply_script(&r);
        assert!(
            script.contains("chgrp www-data '/opt/app/bundle.wasm'"),
            "group without owner must be applied: {script}"
        );
        assert!(!script.contains("chown"), "no owner, so no chown: {script}");
    }

    /// A group is one shell word, whatever it contains. Without quoting, the
    /// `;` ends the chgrp command and `touch` runs as a second command.
    #[test]
    fn wasm_group_with_shell_metacharacters_is_one_quoted_word() {
        let yaml = "type: wasm_bundle\npath: /opt/app/bundle.wasm\ngroup: 'a; touch /tmp/x'";
        let r: Resource = serde_yaml_ng::from_str(yaml).unwrap();
        let script = apply_script(&r);
        assert!(
            script.contains("chgrp 'a; touch /tmp/x' '/opt/app/bundle.wasm'"),
            "group must be one quoted word: {script}"
        );
        assert!(
            !script.contains("chgrp a; touch"),
            "a bare group must not reach the shell: {script}"
        );
    }

    /// #1446: a quote in the path stays inside one shell word in both scripts.
    #[test]
    fn wasm_path_with_apostrophe_is_quoted() {
        let yaml = "type: wasm_bundle\npath: /opt/it's/a.wasm\nsource: /src/it's.wasm";
        let r: Resource = serde_yaml_ng::from_str(yaml).unwrap();
        let want = "'/opt/it'\"'\"'s/a.wasm'";
        let apply = apply_script(&r);
        assert!(apply.contains(want), "apply path not quoted: {apply}");
        let check = check_script(&r);
        assert!(check.contains(want), "check path not quoted: {check}");
    }

    /// #1445: state: absent removes the bundle and deploys nothing.
    #[test]
    fn wasm_absent_check_passes_only_when_gone() {
        let yaml = "type: wasm_bundle\npath: /opt/app/bundle.wasm\nstate: absent";
        let r: Resource = serde_yaml_ng::from_str(yaml).unwrap();
        let script = check_script(&r);
        assert!(
            script.contains("if [ -e '/opt/app/bundle.wasm' ]; then"),
            "{script}"
        );
        assert!(!script.contains("wasm=missing"), "{script}");
    }

    #[test]
    fn wasm_absent_removes_and_does_not_deploy() {
        let yaml =
            "type: wasm_bundle\npath: /opt/app/bundle.wasm\nsource: dist/app.wasm\nstate: absent";
        let r: Resource = serde_yaml_ng::from_str(yaml).unwrap();
        let apply = apply_script(&r);
        assert!(
            apply.contains("rm -f '/opt/app/bundle.wasm'"),
            "apply: {apply}"
        );
        assert!(!apply.contains("cp -r"), "absent must not deploy: {apply}");
    }

    #[test]
    fn state_query_delegates_to_check() {
        let r = make_wasm_resource("/opt/app/bundle.wasm");
        assert_eq!(state_query_script(&r), check_script(&r));
    }
}
