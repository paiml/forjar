//! Which plan changes must never print their content (the secret withhold rule).
//!
//! Split out of `print_helpers` so that file stays under its size budget.

use crate::core::types;

/// True when a change's content must never reach the terminal: the resource is
/// `sensitive: true`, or its raw content names a secret. Resolving the diff
/// content (#1282) resolves secrets too, so without this `forjar plan` printed
/// a decrypted credential.
pub(crate) fn content_withheld(
    change: &types::PlannedChange,
    config: &types::ForjarConfig,
) -> bool {
    config
        .resources
        .get(&change.resource_id)
        .is_some_and(|r| r.sensitive || r.content.as_deref().is_some_and(names_secret))
}

/// True when `content` carries a value that resolves to a secret:
/// - a `{{ secrets.* }}` template, however the braces are spaced (the resolver
///   trims the key, so `{{ secrets.x }}` and `{{\tsecrets.x}}` resolve alike);
/// - a `{{ env(...) }}` call, which reads an environment variable (often a
///   credential); a nested `default(env(...), ...)` counts too;
/// - an `ENC[age,...]` marker, which the resolver decrypts in place.
fn names_secret(content: &str) -> bool {
    content.contains("ENC[")
        || content.match_indices("{{").any(|(open, _)| {
            content[open + 2..].split("}}").next().is_some_and(|inner| {
                let inner = inner.trim();
                inner.starts_with("secrets.") || inner.contains("env(")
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

    fn withheld_for(content_expr: &str) -> bool {
        let base = "version: \"1.0\"\nname: t\nsecrets:\n  provider: env\nmachines:\n  m:\n    hostname: m\n    addr: 127.0.0.1\nresources:\n  a:\n    type: file\n    machine: m\n    path: /tmp/a\n";
        let yaml = format!("{base}    content: \"{content_expr}\"\n");
        let cfg = crate::core::parser::parse_config(&yaml).expect("parse");
        content_withheld(&change(), &cfg)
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

    /// `env()` reads an environment variable, so it is withheld, including when
    /// it is nested inside another function.
    #[test]
    fn env_calls_are_withheld() {
        assert!(withheld_for("token={{env(\\\"HOME\\\")}}"));
        assert!(withheld_for(
            "token={{ default(env(\\\"X\\\"), \\\"y\\\") }}"
        ));
    }

    /// An encrypted marker is decrypted by the resolver, so it is withheld.
    #[test]
    fn encrypted_markers_are_withheld() {
        assert!(withheld_for("token=ENC[age,YWJj]"));
    }

    #[test]
    fn plain_content_and_unrelated_braces_are_not_withheld() {
        assert!(!withheld_for("plain text"));
        assert!(!withheld_for("text {{ params.secrets }} done"));
        assert!(!withheld_for("{{ upper(\\\"abc\\\") }}"));
    }
}
