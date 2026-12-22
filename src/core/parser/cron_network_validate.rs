//! Cron and network resource required-field validation, split out of
//! `resource_types.rs` to keep that file under the 500-line limit.

use super::*;

pub(super) fn validate_cron(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.name.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (cron) has no name"),
        });
    }
    if resource.schedule.is_none() && resource.state.as_deref() != Some("absent") {
        errors.push(ValidationError {
            message: format!("resource '{id}' (cron) has no schedule"),
        });
    }
    if let Some(ref sched) = resource.schedule {
        // Skip templates and cron keywords (@daily, @weekly, etc.)
        let is_keyword = sched.starts_with('@');
        let is_template = sched.contains("{{");
        if !is_keyword && !is_template {
            let fields: Vec<&str> = sched.split_whitespace().collect();
            if fields.len() != 5 {
                errors.push(ValidationError {
                    message: format!(
                        "resource '{id}' (cron) schedule '{sched}' must have exactly 5 fields (min hour dom mon dow)"
                    ),
                });
            }
        }
    }
    if resource.command.is_none() && resource.state.as_deref() != Some("absent") {
        errors.push(ValidationError {
            message: format!("resource '{id}' (cron) has no command"),
        });
    }
    if let Some(ref state) = resource.state {
        let valid = ["present", "absent"];
        if !valid.contains(&state.as_str()) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (cron) has invalid state '{state}' (expected: present, absent)"
                ),
            });
        }
    }
}

pub(super) fn validate_network(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.port.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (network) has no port"),
        });
    }
    if let Some(ref proto) = resource.protocol {
        let valid = ["tcp", "udp"];
        if !valid.contains(&proto.as_str()) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (network) has invalid protocol '{proto}' (expected: tcp, udp)"
                ),
            });
        }
    }
    if let Some(ref action) = resource.action {
        let valid = ["allow", "deny", "reject"];
        if !valid.contains(&action.as_str()) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (network) has invalid action '{action}' (expected: allow, deny, reject)"
                ),
            });
        }
    }
}

#[cfg(test)]
mod tests_validate_cron {
    use super::*;
    use crate::core::types::ResourceType;

    fn cron(
        name: Option<&str>,
        schedule: Option<&str>,
        command: Option<&str>,
        state: Option<&str>,
    ) -> Resource {
        Resource {
            resource_type: ResourceType::Cron,
            name: name.map(str::to_string),
            schedule: schedule.map(str::to_string),
            command: command.map(str::to_string),
            state: state.map(str::to_string),
            ..Default::default()
        }
    }

    fn messages(r: &Resource) -> Vec<String> {
        let mut e = Vec::new();
        validate_cron("c", r, &mut e);
        e.into_iter().map(|x| x.message).collect()
    }

    #[test]
    fn a_complete_cron_resource_passes() {
        let r = cron(
            Some("job"),
            Some("0 3 * * *"),
            Some("backup"),
            Some("present"),
        );
        assert!(messages(&r).is_empty(), "{:?}", messages(&r));
    }

    #[test]
    fn a_schedule_with_four_or_six_fields_is_refused() {
        for sched in ["0 3 * *", "0 3 * * * *"] {
            let e = messages(&cron(Some("job"), Some(sched), Some("x"), None));
            assert_eq!(e.len(), 1, "{sched}: {e:?}");
            assert!(e[0].contains("must have exactly 5 fields"), "{e:?}");
        }
    }

    #[test]
    fn five_fields_is_accepted_however_the_whitespace_falls() {
        let r = cron(Some("job"), Some("  0   3 * * *  "), Some("x"), None);
        assert!(messages(&r).is_empty(), "{:?}", messages(&r));
    }

    #[test]
    fn a_keyword_or_a_template_skips_the_field_count() {
        assert!(messages(&cron(Some("job"), Some("@daily"), Some("x"), None)).is_empty());
        assert!(messages(&cron(
            Some("job"),
            Some("{{params.sched}}"),
            Some("x"),
            None
        ))
        .is_empty());
    }

    #[test]
    fn an_absent_cron_needs_no_schedule_or_command() {
        assert!(messages(&cron(Some("job"), None, None, Some("absent"))).is_empty());
    }

    #[test]
    fn a_present_cron_without_schedule_or_command_is_refused_twice() {
        let e = messages(&cron(Some("job"), None, None, Some("present")));
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(e[0].contains("has no schedule"), "{e:?}");
        assert!(e[1].contains("has no command"), "{e:?}");
    }

    #[test]
    fn a_cron_without_a_name_is_refused() {
        let e = messages(&cron(None, Some("0 3 * * *"), Some("x"), None));
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("has no name"), "{e:?}");
    }

    #[test]
    fn an_unknown_state_is_refused() {
        let e = messages(&cron(
            Some("job"),
            Some("0 3 * * *"),
            Some("x"),
            Some("latest"),
        ));
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("invalid state 'latest'"), "{e:?}");
    }
}
