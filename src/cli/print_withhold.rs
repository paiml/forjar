//! Which plan changes must never print their content (the secret withhold rule).
//!
//! Split out of `print_helpers` so that file stays under its size budget.

use crate::core::types;

/// True when a change's content must never reach the terminal: the resource is
/// `sensitive: true`, or its raw content names a secret, directly or through a
/// param it references. Resolving the diff content (#1282) resolves secrets too,
/// so without this `forjar plan` printed a decrypted credential.
pub(crate) fn content_withheld(
    change: &types::PlannedChange,
    config: &types::ForjarConfig,
) -> bool {
    config.resources.get(&change.resource_id).is_some_and(|r| {
        r.sensitive
            || r.content
                .as_deref()
                .is_some_and(|c| names_secret(c, &config.params, 1))
    })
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
        content_withheld(&change(), &cfg)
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

    #[test]
    fn plain_content_and_unrelated_braces_are_not_withheld() {
        assert!(!withheld_for("plain text"));
        assert!(!withheld_for("text {{ params.secrets }} done"));
        assert!(!withheld_for("{{ upper(\\\"abc\\\") }}"));
        let plain = "params:\n  name: \"web\"\n";
        assert!(!withheld_with("host={{params.name}}", plain));
    }
}
