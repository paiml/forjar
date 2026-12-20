//! FJ-032: Network/firewall resource handler.
//!
//! Manages firewall rules via ufw (Uncomplicated Firewall).
//! PMAT-038: Includes ufw availability guard — gracefully skips in
//! environments without ufw (e.g. Docker containers).

use crate::core::shell_escape::{is_valid_ufw_action, sh_squote};
use crate::core::types::Resource;
use crate::resources::verdict;

/// Shell guard that detects ufw availability.
/// If ufw is not found, prints a warning and exits 0 (skip).
/// FJ-2720: the CHECK-path ufw guard, exiting 2 = NOT APPLICABLE.
///
/// Same reasoning as the systemd guard: `check` reads the exit code as the
/// verdict, so exiting 0 on a host without ufw claims every firewall rule is
/// in place. `cli::check` maps 2 to SKIP — forjar cannot observe firewall
/// state without a firewall, and that is neither a pass nor a failure.
const UFW_CHECK_GUARD: &str = "\
if ! command -v ufw >/dev/null 2>&1; then\n  \
  echo 'FORJAR_SKIP: ufw not found - firewall state is not observable here'\n  \
  exit 2\n\
fi";

const UFW_GUARD: &str = "\
if ! command -v ufw >/dev/null 2>&1; then\n  \
  echo 'FORJAR_WARN: ufw not found - skipping network resource (no firewall)'\n  \
  exit 0\n\
fi";

/// FJ-154: resolve the ufw action, falling back to `allow` for any value that
/// is not one of the fixed ufw verbs. This lets the action be interpolated as
/// a bare (unquoted) token without risking command injection.
fn safe_action(resource: &Resource) -> &str {
    let action = resource.action.as_deref().unwrap_or("allow");
    if is_valid_ufw_action(action) {
        action
    } else {
        "allow"
    }
}

/// Build the `to any port '<port>' proto '<proto>'` rule fragment, with the
/// optional `from '<addr>'` prefix. All data fields are shell-escaped.
fn rule_parts(resource: &Resource) -> String {
    let port = resource.port.as_deref().unwrap_or("0");
    let protocol = resource.protocol.as_deref().unwrap_or("tcp");
    let mut parts = vec![];
    if let Some(ref from) = resource.from_addr {
        parts.push(format!("from {}", sh_squote(from)));
    }
    parts.push(format!(
        "to any port {} proto {}",
        sh_squote(port),
        sh_squote(protocol)
    ));
    parts.join(" ")
}

/// Generate shell script to check if a firewall rule exists.
pub fn check_script(resource: &Resource) -> String {
    let port = resource.port.as_deref().unwrap_or("0");
    let protocol = resource.protocol.as_deref().unwrap_or("tcp");
    let action = safe_action(resource);
    // ufw prints `8080/tcp ALLOW IN ...`: the port comes before the action.
    // PR review: anchor the port token (as state_query does) so 22/tcp never matches 2222/tcp.
    let grep = sh_squote(&format!(
        "(^|[[:space:]]){port}/{protocol}([[:space:]]|$).*{action}"
    ));
    // #1421: `state: absent` converges when no matching rule exists. The check
    // used to ignore `state` and always demand the rule.
    // #1420: ufw prints `ALLOW IN`, so the action match is case-insensitive.
    let verdict = if resource.state.as_deref() == Some("absent") {
        verdict::single(
            &format!("! ufw status numbered 2>/dev/null | grep -qiE {grep}"),
            &format!("missing:{port}"),
            &format!("exists:{port}"),
        )
    } else {
        verdict::single(
            &format!("ufw status numbered 2>/dev/null | grep -qiE {grep}"),
            &format!("exists:{port}"),
            &format!("missing:{port}"),
        )
    };
    format!("{UFW_CHECK_GUARD}\n{verdict}")
}

/// Generate shell script to add/remove a firewall rule.
pub fn apply_script(resource: &Resource) -> String {
    let action = safe_action(resource);
    let state = resource.state.as_deref().unwrap_or("present");
    let parts = rule_parts(resource);

    let mut lines = vec![
        "set -euo pipefail".to_string(),
        UFW_GUARD.to_string(),
        "SUDO=\"\"".to_string(),
        "[ \"$(id -u)\" -ne 0 ] && SUDO=\"sudo\"".to_string(),
        // Ensure ufw is enabled
        "$SUDO ufw --force enable".to_string(),
    ];

    match state {
        "absent" => {
            lines.push(format!("$SUDO ufw delete {action} {parts} || true"));
        }
        _ => {
            if let Some(ref comment) = resource.name {
                lines.push(format!(
                    "$SUDO ufw {action} {parts} comment {}",
                    sh_squote(comment)
                ));
            } else {
                lines.push(format!("$SUDO ufw {action} {parts}"));
            }
        }
    }

    lines.join("\n")
}

/// Generate shell to query firewall state (for BLAKE3 hashing).
pub fn state_query_script(resource: &Resource) -> String {
    let port = resource.port.as_deref().unwrap_or("0");
    let protocol = resource.protocol.as_deref().unwrap_or("tcp");
    // #1422: match the whole `port/protocol` token, so port 22 ignores 2222/tcp.
    let token = sh_squote(&format!("(^|[[:space:]]){port}/{protocol}([[:space:]]|$)"));
    format!(
        "{UFW_GUARD}\nufw status verbose 2>/dev/null | grep -E {} || echo {}",
        token,
        sh_squote(&format!("rule=MISSING:{port}"))
    )
}

#[cfg(test)]
mod fj154_tests {
    use super::*;
    use crate::core::types::{MachineTarget, ResourceType};

    fn net_resource() -> Resource {
        Resource {
            resource_type: ResourceType::Network,
            machine: MachineTarget::Single("m1".to_string()),
            port: Some("443".to_string()),
            protocol: Some("tcp".to_string()),
            action: Some("allow".to_string()),
            from_addr: Some("10.0.0.0/8".to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn fj154_injected_action_falls_back_to_allow() {
        // Defect #15: `allow; reboot #` is not a ufw verb → forced to `allow`.
        let mut r = net_resource();
        r.action = Some("allow; reboot #".to_string());
        let script = apply_script(&r);
        assert!(script.contains("$SUDO ufw allow "), "{script}");
        assert!(!script.contains("reboot"), "{script}");
    }

    #[test]
    fn fj154_from_addr_quote_neutralized() {
        let mut r = net_resource();
        r.from_addr = Some("10.0.0.1';reboot;'".to_string());
        let script = apply_script(&r);
        assert!(script.contains("'\"'\"'"), "{script}");
        assert!(!script.contains("from '10.0.0.1';reboot"), "{script}");
    }

    #[test]
    fn fj154_comment_quote_neutralized() {
        let mut r = net_resource();
        r.name = Some("c';reboot;'".to_string());
        let script = apply_script(&r);
        assert!(script.contains("'\"'\"'"), "{script}");
        assert!(!script.contains("comment 'c';reboot"), "{script}");
    }

    #[test]
    fn fj154_benign_unchanged() {
        let r = net_resource();
        let script = apply_script(&r);
        assert!(
            script.contains("$SUDO ufw allow from '10.0.0.0/8' to any port '443' proto 'tcp'"),
            "{script}"
        );
        assert!(check_script(&r).contains("exists:443"));
        assert!(state_query_script(&r).contains("rule=MISSING:443"));
    }

    #[test]
    fn fj154_valid_verbs_preserved() {
        for verb in ["allow", "deny", "reject", "limit"] {
            let mut r = net_resource();
            r.action = Some(verb.to_string());
            let script = apply_script(&r);
            assert!(script.contains(&format!("$SUDO ufw {verb} ")), "{script}");
        }
    }
}

#[cfg(test)]
mod safe_action_tests {
    use super::*;
    use crate::core::types::{MachineTarget, ResourceType};

    fn rule(action: Option<&str>) -> Resource {
        Resource {
            resource_type: ResourceType::Network,
            machine: MachineTarget::Single("m1".to_string()),
            port: Some("8080".to_string()),
            protocol: Some("tcp".to_string()),
            action: action.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn unset_action_defaults_to_allow() {
        let script = apply_script(&rule(None));
        assert!(script.contains("$SUDO ufw allow "), "{script}");
        assert!(!script.contains("ufw deny"), "{script}");
    }

    #[test]
    fn fixed_verbs_pass_through_and_a_case_variant_falls_back() {
        let script = apply_script(&rule(Some("deny")));
        assert!(script.contains("$SUDO ufw deny "), "{script}");
        let script = apply_script(&rule(Some("limit")));
        assert!(script.contains("$SUDO ufw limit "), "{script}");
        let script = apply_script(&rule(Some("DENY")));
        assert!(script.contains("$SUDO ufw allow "), "{script}");
        assert!(!script.contains("DENY"), "{script}");
    }

    #[test]
    fn a_non_verb_one_step_past_a_fixed_verb_falls_back_to_allow() {
        for bad in ["drop", "limits"] {
            let script = apply_script(&rule(Some(bad)));
            assert!(script.contains("$SUDO ufw allow "), "{bad}: {script}");
            assert!(!script.contains(bad), "{bad}: {script}");
        }
    }
}
