//! Private filter and template-resolution helpers of the planner, moved out of
//! `mod.rs` unchanged (only visibility widened to `pub(super)`) to keep it under the
//! file-health line limit. Re-imported in `mod.rs`, so call sites are unchanged.

use crate::core::resolver;
use crate::core::types::*;

/// Check if a resource passes the tag filter.
pub(super) fn passes_tag_filter(resource: &Resource, tag_filter: Option<&str>) -> bool {
    match tag_filter {
        Some(tag) => resource.tags.iter().any(|t| t == tag),
        None => true,
    }
}

/// Resolve resource templates, falling back to unresolved resource on error.
///
/// FJ-154 / #19: Resolve with the SAME `SecretsConfig` the executor uses
/// (`resolve_resource_templates_with_secrets(.., &config.secrets)`), so the
/// planner-computed desired hash matches the executor-stored hash. Resolving
/// with the default (env) provider here made every secret-bearing resource
/// replan as a spurious Update forever, violating f(f(x)) = f(x).
pub(super) fn resolve_or_fallback(
    resource_id: &str,
    resource: &Resource,
    config: &ForjarConfig,
) -> Resource {
    resolver::resolve_or_fallback(
        resource_id,
        resource,
        &config.params,
        &config.machines,
        &config.secrets,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tagged(tags: &[&str]) -> Resource {
        Resource {
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ..Resource::default()
        }
    }

    #[test]
    fn no_filter_passes_a_tagged_and_an_untagged_resource() {
        assert!(passes_tag_filter(&Resource::default(), None));
        assert!(passes_tag_filter(&tagged(&["web"]), None));
    }

    #[test]
    fn filter_passes_a_resource_that_carries_the_tag_among_others() {
        assert!(passes_tag_filter(&tagged(&["api", "web"]), Some("web")));
        assert!(passes_tag_filter(&tagged(&["web"]), Some("web")));
    }

    #[test]
    fn filter_refuses_a_resource_without_the_tag() {
        assert!(!passes_tag_filter(&tagged(&["api"]), Some("web")));
        assert!(!passes_tag_filter(&Resource::default(), Some("web")));
    }

    #[test]
    fn tag_match_is_exact_one_step_on_each_side() {
        assert!(!passes_tag_filter(&tagged(&["webs"]), Some("web")));
        assert!(!passes_tag_filter(&tagged(&["we"]), Some("web")));
        assert!(passes_tag_filter(&tagged(&["web"]), Some("web")));
    }
}
