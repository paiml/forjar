//! FJ-037: `backup_sync` declaration validation.

use super::*;

/// A backup must name a real remote and at least one existing-looking source.
pub(super) fn validate_backup_sync(
    id: &str,
    resource: &Resource,
    errors: &mut Vec<ValidationError>,
) {
    if let Err(e) = crate::resources::backup_sync::backup_of(resource) {
        errors.push(ValidationError {
            message: format!("resource '{id}' (backup_sync): {e}"),
        });
        return;
    }
    // A literal token in the repo is a committed bearer credential. Templates
    // (`{{secrets.x}}`) are the supported form; anything else is refused here
    // rather than discovered in a git history audit later.
    if let Some(t) = resource.backup.token.as_deref() {
        if !t.contains("{{") && t.len() > 24 {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (backup_sync) has a literal `backup_token`. Use \
                     `{{{{secrets.NAME}}}}` so the credential is resolved through the \
                     secrets provider instead of being committed."
                ),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::BackupSpec;

    fn backup_with(remote: Option<&str>, token: &str) -> Resource {
        Resource {
            backup: BackupSpec {
                remote: remote.map(String::from),
                source: vec!["/srv/media".into()],
                token: Some(token.into()),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn messages_of(resource: &Resource) -> Vec<String> {
        let mut errors = Vec::new();
        validate_backup_sync("b1", resource, &mut errors);
        errors.into_iter().map(|e| e.message).collect()
    }

    #[test]
    fn literal_token_of_25_bytes_is_refused() {
        let msgs = messages_of(&backup_with(
            Some("gdrive:media"),
            "abcdefghijklmnopqrstuvwxy",
        ));
        assert_eq!(msgs.len(), 1, "{msgs:?}");
        assert!(
            msgs[0].starts_with("resource 'b1' (backup_sync) has a literal `backup_token`."),
            "{msgs:?}"
        );
    }

    #[test]
    fn literal_token_of_24_bytes_is_accepted() {
        let msgs = messages_of(&backup_with(
            Some("gdrive:media"),
            "abcdefghijklmnopqrstuvwx",
        ));
        assert!(msgs.is_empty(), "{msgs:?}");
    }

    #[test]
    fn templated_token_of_more_than_24_bytes_is_accepted() {
        let msgs = messages_of(&backup_with(
            Some("gdrive:media"),
            "{{secrets.backup_token_for_media}}",
        ));
        assert!(msgs.is_empty(), "{msgs:?}");
    }

    #[test]
    fn missing_remote_reports_only_the_remote_error_for_a_literal_token() {
        let msgs = messages_of(&backup_with(None, "abcdefghijklmnopqrstuvwxyz0123"));
        assert_eq!(msgs.len(), 1, "{msgs:?}");
        assert!(
            msgs[0]
                .starts_with("resource 'b1' (backup_sync): backup_sync requires `backup_remote`"),
            "{msgs:?}"
        );
    }
}
