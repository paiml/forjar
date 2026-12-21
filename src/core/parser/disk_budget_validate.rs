//! FJ-036: `disk_budget` declaration validation.
//!
//! Split out of `resource_types.rs` to keep that file under the 500-line
//! module gate.

use super::*;

/// FJ-036: a budget must name a filesystem, have coherent watermarks, and be
/// able to actually reclaim something.
pub(super) fn validate_disk_budget(
    id: &str,
    resource: &Resource,
    errors: &mut Vec<ValidationError>,
) {
    if let Err(e) = crate::resources::disk_budget::budget_of(resource) {
        errors.push(ValidationError {
            message: format!("resource '{id}' (disk_budget): {e}"),
        });
        return;
    }
    // A budget with no reclaim rules can observe pressure but never relieve it:
    // every triggered pass would fail its target and the unit would sit failed
    // forever. Refuse it at parse time rather than shipping a permanent alarm.
    if resource.budget.reclaim.is_empty() {
        errors.push(ValidationError {
            message: format!(
                "resource '{id}' (disk_budget) declares no `budget_reclaim` rules — it could \
                 detect pressure but never relieve it"
            ),
        });
    }
    for (i, rule) in resource.budget.reclaim.iter().enumerate() {
        if rule.name.is_empty() {
            errors.push(ValidationError {
                message: format!("resource '{id}' (disk_budget) reclaim rule #{i} has no name"),
            });
        }
        if rule.roots.is_empty() {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (disk_budget) reclaim rule '{}' has no roots",
                    rule.name
                ),
            });
        }
        for root in &rule.roots {
            // Validation runs on the RAW config, before template resolution, so
            // a templated root (`{{params.home}}/src`) is not yet absolute and
            // must be skipped here — same convention as `validate_cron`'s
            // schedule check. The resolver expands `budget_reclaim[].roots`, and
            // an unexpanded template would simply match nothing at reap time.
            if root.contains("{{") {
                continue;
            }
            if !root.starts_with('/') {
                errors.push(ValidationError {
                    message: format!(
                        "resource '{id}' (disk_budget) reclaim rule '{}' root '{root}' is not \
                         absolute",
                        rule.name
                    ),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::validate_disk_budget;
    use crate::core::types::{DiskBudgetSpec, ReclaimRule, Resource, ResourceType};

    fn budget(path: Option<&str>, rules: Vec<ReclaimRule>) -> Resource {
        Resource {
            resource_type: ResourceType::DiskBudget,
            path: path.map(str::to_string),
            budget: DiskBudgetSpec {
                reclaim: rules,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn rule(name: &str, roots: &[&str]) -> ReclaimRule {
        ReclaimRule {
            name: name.to_string(),
            roots: roots.iter().map(|r| r.to_string()).collect(),
            ..Default::default()
        }
    }

    fn messages(id: &str, resource: &Resource) -> Vec<String> {
        let mut errors = Vec::new();
        validate_disk_budget(id, resource, &mut errors);
        errors.into_iter().map(|e| e.message).collect()
    }

    #[test]
    fn named_rules_with_absolute_roots_pass() {
        let r = budget(Some("/srv/media"), vec![rule("tmp", &["/srv/media"])]);
        assert!(messages("media", &r).is_empty());
        // "/a" is the shortest absolute root that budget_of accepts ("/" is refused there).
        let r = budget(Some("/srv/media"), vec![rule("cache", &["/a", "/var/tmp"])]);
        assert!(messages("cache", &r).is_empty());
    }

    #[test]
    fn budget_without_reclaim_rules_is_refused() {
        let m = messages("media", &budget(Some("/srv/media"), vec![]));
        assert_eq!(m.len(), 1);
        assert!(m[0].starts_with("resource 'media' (disk_budget) declares no `budget_reclaim`"));
        let m = messages("cache", &budget(Some("/var/cache"), vec![]));
        assert_eq!(m.len(), 1);
        assert!(m[0].starts_with("resource 'cache' (disk_budget) declares no `budget_reclaim`"));
    }

    #[test]
    fn unnamed_rule_is_reported_by_its_index() {
        let r = budget(
            Some("/srv/media"),
            vec![rule("tmp", &["/srv"]), rule("", &["/srv"])],
        );
        let m = messages("media", &r);
        assert_eq!(m.len(), 1);
        assert_eq!(
            m[0],
            "resource 'media' (disk_budget) reclaim rule #1 has no name"
        );
        let r = budget(Some("/srv/media"), vec![rule("", &["/a"])]);
        assert_eq!(
            messages("cache", &r),
            ["resource 'cache' (disk_budget) reclaim rule #0 has no name"]
        );
    }

    #[test]
    fn rule_without_roots_is_reported_by_its_name() {
        let m = messages("media", &budget(Some("/srv/media"), vec![rule("tmp", &[])]));
        assert_eq!(
            m,
            ["resource 'media' (disk_budget) reclaim rule 'tmp' has no roots"]
        );
        let m = messages(
            "cache",
            &budget(Some("/var/cache"), vec![rule("scratch", &[])]),
        );
        assert_eq!(
            m,
            ["resource 'cache' (disk_budget) reclaim rule 'scratch' has no roots"]
        );
    }

    #[test]
    fn relative_root_is_refused_and_leading_slash_decides() {
        // One step each side: "/a" is absolute, "a" is not.
        let r = budget(Some("/srv/media"), vec![rule("tmp", &["/a", "a"])]);
        assert_eq!(
            messages("media", &r),
            ["resource 'media' (disk_budget) reclaim rule 'tmp' root 'a' is not absolute"]
        );
        let r = budget(Some("/srv/media"), vec![rule("scratch", &["srv/data"])]);
        assert_eq!(
            messages("cache", &r),
            ["resource 'cache' (disk_budget) reclaim rule 'scratch' root 'srv/data' is not absolute"]
        );
    }

    #[test]
    fn templated_root_is_skipped_but_single_brace_is_judged() {
        let r = budget(
            Some("/srv/media"),
            vec![
                rule("home", &["{{params.home}}/src"]),
                rule("x", &["rel/{{p}}"]),
            ],
        );
        assert!(messages("media", &r).is_empty());
        // `{p}` has no `{{`, so it is not a template and must be absolute.
        let r = budget(Some("/srv/media"), vec![rule("home", &["{p}/src"])]);
        assert_eq!(
            messages("media", &r),
            ["resource 'media' (disk_budget) reclaim rule 'home' root '{p}/src' is not absolute"]
        );
    }

    #[test]
    fn missing_path_stops_before_the_rule_checks() {
        let r = budget(None, vec![rule("", &[])]);
        assert_eq!(
            messages("media", &r),
            ["resource 'media' (disk_budget): disk_budget requires `path` (the filesystem to budget)"]
        );
    }
}
