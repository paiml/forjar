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
    /// `path` on Update only.
    Show(String, Option<String>),
}

/// Decide what the diff of `change` may print.
///
/// The resource is `Withheld` when it is `sensitive: true`, when its raw content
/// names a secret by spelling ([`names_secret`], a cheap pre-check), or, the
/// real guard, when RESOLVING it substituted a value from a secret-bearing
/// source (`secrets.*`, `env()`, a param that is or holds an `ENC[age,...]`
/// marker or secret reference, the decrypt step). Spelling cannot enumerate every
/// route to a secret; the resolved value's provenance can (#1337).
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
    if resource.sensitive
        || resource
            .content
            .as_deref()
            .is_some_and(|c| names_secret(c, &config.params, 1))
    {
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
        resolved
            .path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
    } else {
        None
    };
    DiffContent::Show(content, old_content)
}

/// True when the diff of `change` is withheld (see [`diff_content`]).
#[cfg(test)]
pub(crate) fn content_withheld(
    change: &types::PlannedChange,
    config: &types::ForjarConfig,
) -> bool {
    matches!(diff_content(change, config), DiffContent::Withheld)
}

/// True when `content` carries a value that resolves to a secret:
/// - a `{{ secrets.* }}` template, however the braces are spaced (the resolver
///   trims the key, so `{{ secrets.x }}` and `{{\tsecrets.x}}` resolve alike);
/// - a `{{ env(...) }}` call, with any spacing inside the call (`env (X)`,
///   `env ( "X" )`), since it reads an environment variable; a nested
///   `default(env(...), ...)` counts too;
/// - an `ENC[age,...]` marker, which the resolver decrypts in place;
/// - a `{{ params.NAME }}` whose value names a secret by any of the rules above.
///   `depth` bounds that param lookup, so a param naming a param is checked once.
fn names_secret(
    content: &str,
    params: &std::collections::HashMap<String, serde_yaml_ng::Value>,
    depth: u8,
) -> bool {
    if content.contains("ENC[") {
        return true;
    }
    content.match_indices("{{").any(|(open, _)| {
        content[open + 2..].split("}}").next().is_some_and(|inner| {
            // Whitespace is not significant inside a template expression.
            let squeezed: String = inner.chars().filter(|c| !c.is_whitespace()).collect();
            if squeezed.starts_with("secrets.") || squeezed.contains("env(") {
                return true;
            }
            if depth == 0 {
                return false;
            }
            squeezed.strip_prefix("params.").is_some_and(|name| {
                params.get(name).is_some_and(|value| {
                    let text = serde_yaml_ng::to_string(value).unwrap_or_default();
                    names_secret(&text, params, depth - 1)
                })
            })
        })
    })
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

    #[test]
    fn plain_content_and_unrelated_braces_are_not_withheld() {
        assert!(!withheld_for("plain text"));
        assert!(!withheld_for("text {{ params.secrets }} done"));
        assert!(!withheld_for("{{ upper(\\\"abc\\\") }}"));
        let plain = "params:\n  name: \"web\"\n";
        assert!(!withheld_with("host={{params.name}}", plain));
    }
}
