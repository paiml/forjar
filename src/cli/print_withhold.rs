//! Which plan changes must never print their content (the secret withhold rule).
//!
//! Split out of `print_helpers` so that file stays under its size budget.

use crate::core::{resolver, types};

/// What a plan change's content diff may show.
pub(crate) enum DiffContent {
    /// Nothing to diff (not a create/update, or the resource has no content).
    None,
    /// The content is secret-bearing; it is never resolved into the output.
    Withheld,
    /// `(new_content, old_content)`; `old_content` is read from the resolved
    /// `path` on Update only, and only when that file is world-readable.
    Show(String, Option<String>),
}

/// Decide what the diff of `change` may print.
///
/// The resource is `Withheld` when [`resolver::is_secret_bearing`] says any of
/// its fields can resolve a secret (`sensitive: true`, `secrets.*`, `env()`, an
/// `ENC[age,...]` marker, or a param or data source reaching one, whatever the
/// spacing or function nesting), or, as a second guard, when RESOLVING it
/// substituted a value from a secret-bearing source (#1337).
pub(crate) fn diff_content(
    change: &types::PlannedChange,
    config: &types::ForjarConfig,
) -> DiffContent {
    if !matches!(
        change.action,
        types::PlanAction::Create | types::PlanAction::Update
    ) {
        return DiffContent::None;
    }
    let Some(resource) = config.resources.get(&change.resource_id) else {
        return DiffContent::None;
    };
    if resolver::is_secret_bearing(resource, &config.params) {
        return DiffContent::Withheld;
    }
    let (resolved, tainted) = resolver::resolve_or_fallback_tainted(
        &change.resource_id,
        resource,
        &config.params,
        &config.machines,
        &config.secrets,
    );
    if tainted {
        return DiffContent::Withheld;
    }
    let Some(content) = resolved.content else {
        return DiffContent::None;
    };
    let old_content = if matches!(change.action, types::PlanAction::Update) {
        resolved.path.as_deref().and_then(read_if_world_readable)
    } else {
        None
    };
    DiffContent::Show(content, old_content)
}

/// #1337: the OLD side of an Update diff is whatever is on disk at the
/// resource's path now, which is not the declaration: a file the operator
/// already holds a secret in (an earlier apply, a hand edit, a different
/// tool) would be printed by `plan`. Only a file any local user could read
/// anyway is shown; anything else has no old side.
#[cfg(unix)]
fn read_if_world_readable(path: &str) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(path).ok()?;
    if meta.permissions().mode() & 0o004 == 0 {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// Without a mode bit to read, no old side is shown.
#[cfg(not(unix))]
fn read_if_world_readable(_path: &str) -> Option<String> {
    None
}

/// True when the diff of `change` is withheld (see [`diff_content`]).
#[cfg(test)]
pub(crate) fn content_withheld(
    change: &types::PlannedChange,
    config: &types::ForjarConfig,
) -> bool {
    matches!(diff_content(change, config), DiffContent::Withheld)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::PlanAction;

    fn change() -> types::PlannedChange {
        types::PlannedChange {
            resource_id: "a".to_string(),
            resource_type: types::ResourceType::File,
            machine: "m".to_string(),
            action: PlanAction::Create,
            description: "create a".to_string(),
        }
    }

    /// `params_block` is an optional YAML `params:` section (already indented).
    fn withheld_with(content_expr: &str, params_block: &str) -> bool {
        let base = format!(
            "version: \"1.0\"\nname: t\nsecrets:\n  provider: env\n{params_block}machines:\n  m:\n    hostname: m\n    addr: 127.0.0.1\nresources:\n  a:\n    type: file\n    machine: m\n    path: /tmp/a\n"
        );
        let yaml = format!("{base}    content: \"{content_expr}\"\n");
        let cfg = crate::core::parser::parse_config(&yaml).expect("parse");
        matches!(diff_content(&change(), &cfg), DiffContent::Withheld)
    }

    fn withheld_for(content_expr: &str) -> bool {
        withheld_with(content_expr, "")
    }

    /// The resolver trims the key inside `{{ }}`, so spaced and tab-separated
    /// `secrets` references must be withheld too.
    #[test]
    fn spaced_secret_references_are_withheld() {
        for spaced in [
            "{{ secrets.plan-diff-probe-1337 }}",
            "{{secrets.plan-diff-probe-1337 }}",
            "{{ secrets.plan-diff-probe-1337}}",
            "{{\\tsecrets.plan-diff-probe-1337\\t}}",
        ] {
            assert!(withheld_for(&format!("password={spaced}")), "{spaced}");
        }
    }

    /// `env()` reads an environment variable, so it is withheld with any spacing
    /// and when nested inside another function.
    #[test]
    fn env_calls_are_withheld() {
        assert!(withheld_for("token={{env(\\\"HOME\\\")}}"));
        assert!(withheld_for(
            "token={{ default(env(\\\"X\\\"), \\\"y\\\") }}"
        ));
        assert!(withheld_for("token={{env (\\\"X\\\")}}"));
        assert!(withheld_for("token={{ env ( \\\"X\\\" ) }}"));
    }

    /// An encrypted marker is decrypted by the resolver, so it is withheld.
    #[test]
    fn encrypted_markers_are_withheld() {
        assert!(withheld_for("token=ENC[age,YWJj]"));
    }

    /// A param whose value is an encrypted marker or a secret reference reaches
    /// the diff through `{{params.NAME}}`, so the content is withheld too.
    #[test]
    fn indirect_secrets_through_params_are_withheld() {
        let enc = "params:\n  tok: \"ENC[age,YWJj]\"\n";
        assert!(withheld_with("token={{params.tok}}", enc));
        assert!(withheld_with("token={{ params.tok }}", enc));
        let sref = "params:\n  tok: \"{{secrets.db-pass}}\"\n";
        assert!(withheld_with("token={{params.tok}}", sref));
        let envref = "params:\n  tok: \"{{ env (\\\"X\\\") }}\"\n";
        assert!(withheld_with("token={{params.tok}}", envref));
    }

    /// #1337: the withhold decision follows the resolved value's provenance, so
    /// a function wrapping an encrypted or secret-bearing param is withheld
    /// whatever its spelling.
    #[test]
    fn functions_over_secret_params_are_withheld() {
        let enc = "params:\n  tok: \"ENC[age,YWJj]\"\n";
        assert!(withheld_with("token={{ trim(params.tok) }}", enc));
        assert!(withheld_with("token={{ upper(params.tok) }}", enc));
        assert!(withheld_with(
            "token={{ default(params.tok, \\\"y\\\") }}",
            enc
        ));
        let sref = "params:\n  tok: \"{{secrets.db}}\"\n";
        assert!(withheld_with("{{params.tok}}", sref));
        assert!(withheld_with("{{ trim(params.tok) }}", sref));
        // A param chain: a -> b -> ENC.
        let chain = "params:\n  a: \"{{params.b}}\"\n  b: \"ENC[age,YWJj]\"\n";
        assert!(withheld_with("{{params.a}}", chain));
    }

    #[test]
    fn nested_env_in_functions_is_withheld() {
        assert!(withheld_for("{{ default(env(\\\"X\\\"), \\\"y\\\") }}"));
        assert!(withheld_for("{{ upper(trim(env(\\\"X\\\"))) }}"));
    }

    #[test]
    fn plain_params_through_functions_are_not_withheld() {
        let plain = "params:\n  name: \"web\"\n";
        assert!(!withheld_with("{{params.name}}", plain));
        assert!(!withheld_with("{{ trim(params.name) }}", plain));
        assert!(!withheld_with("{{ upper(params.name) }}", plain));
    }

    /// #1337: a secret reached only through a NON-content field (here the
    /// owner, via an env read) still withholds the diff; the old pre-check
    /// read `content` alone.
    #[test]
    fn secret_in_a_non_content_field_is_withheld() {
        let yaml = "version: \"1.0\"\nname: t\nmachines:\n  m:\n    hostname: m\n    addr: 127.0.0.1\nresources:\n  a:\n    type: file\n    machine: m\n    path: /tmp/a\n    owner: \"{{ env (\\\"FJ_OWNER\\\") }}\"\n    content: \"plain\"\n";
        let cfg = crate::core::parser::parse_config(yaml).expect("parse");
        assert!(matches!(
            diff_content(&change(), &cfg),
            DiffContent::Withheld
        ));
    }

    /// `{{data.NAME}}` reads the param `__data__NAME`; an ENC marker there is
    /// withheld before resolution ever runs.
    #[test]
    fn data_source_holding_ciphertext_is_withheld() {
        let enc = "params:\n  __data__cred: \"ENC[age,YWJj]\"\n";
        assert!(withheld_with("token={{ data.cred }}", enc));
    }

    /// #1337: the old side of an Update is read from disk; a 0600 file (which
    /// may hold the secret an earlier apply wrote) is never printed.
    #[cfg(unix)]
    #[test]
    fn update_old_side_is_shown_only_for_world_readable_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("app.conf");
        std::fs::write(&path, "old-secret-value-1337").expect("write");
        let yaml = format!(
            "version: \"1.0\"\nname: t\nmachines:\n  m:\n    hostname: m\n    addr: 127.0.0.1\nresources:\n  a:\n    type: file\n    machine: m\n    path: {}\n    content: \"new\"\n",
            path.display()
        );
        let cfg = crate::core::parser::parse_config(&yaml).expect("parse");
        let mut update = change();
        update.action = PlanAction::Update;
        let old = |mode: u32| {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
            match diff_content(&update, &cfg) {
                DiffContent::Show(_, old) => old,
                _ => panic!("expected Show"),
            }
        };
        assert_eq!(old(0o600), None);
        assert_eq!(old(0o644).as_deref(), Some("old-secret-value-1337"));
    }

    #[test]
    fn plain_content_and_unrelated_braces_are_not_withheld() {
        assert!(!withheld_for("plain text"));
        assert!(!withheld_for("text {{ params.secrets }} done"));
        assert!(!withheld_for("{{ upper(\\\"abc\\\") }}"));
        let plain = "params:\n  name: \"web\"\n";
        assert!(!withheld_with("host={{params.name}}", plain));
    }
}
