//! ufw check and state-query regression tests (#1420, #1421, #1422).
//! Split out of network_b.rs to keep it under the 500-line file-health limit.

#[cfg(test)]
mod tests {
    use crate::core::types::Resource;
    use crate::resources::network::{check_script, state_query_script};
    use crate::resources::network_b::tests::make_network_resource;

    /// #1421: `check` never read `state`, so an absent rule (no matching line in
    /// `ufw status numbered`) always reported missing. Runs the generated script
    /// against a fake `ufw` on PATH.
    fn run_ufw_check(r: &Resource, ufw_output: &str) -> std::process::Output {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("forjar-ufw-{}-{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("fake ufw dir");
        let bin = dir.join("ufw");
        std::fs::write(
            &bin,
            format!("#!/bin/sh\ncat <<'EOF_UFW'\n{ufw_output}\nEOF_UFW\n"),
        )
        .expect("write fake ufw");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        let path = format!(
            "{}:{}",
            dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        std::process::Command::new("bash")
            .arg("-c")
            .arg(check_script(r))
            .env("PATH", path)
            .output()
            .expect("bash")
    }

    #[test]
    fn network_check_absent_is_converged_without_rule() {
        let mut r = make_network_resource("8080", "allow");
        r.state = Some("absent".to_string());
        let out = run_ufw_check(&r, "Status: active");
        assert!(
            out.status.success(),
            "no rule must pass absent: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        // A present rule diverging from absent needs the uppercase ALLOW row
        // to match; that is #1420, not this ticket.
    }

    /// #1420: `ufw status numbered` prints rules in uppercase (`ALLOW IN`), and
    /// the check matched the lowercase action, so a present rule never matched.
    #[test]
    fn network_check_matches_real_ufw_row() {
        let r = make_network_resource("8080", "allow");
        let out = run_ufw_check(&r, "[ 1] 8080/tcp                     ALLOW IN    Anywhere");
        assert!(
            out.status.success(),
            "real ALLOW row must match: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        let out = run_ufw_check(&r, "Status: active");
        assert!(!out.status.success(), "no row must diverge from present");
    }

    /// #1422: the state query grepped the bare port, so `22` matched `2222/tcp`.
    #[test]
    fn network_state_query_port_22_ignores_2222() {
        let r = make_network_resource("22", "allow");
        let script = state_query_script(&r);
        let dir = std::env::temp_dir().join(format!("forjar-ufw-1422-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let bin = dir.join("ufw");
        std::fs::write(
            &bin,
            "#!/bin/sh\necho '2222/tcp                   ALLOW IN    Anywhere'\n",
        )
        .expect("write");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        let path = format!(
            "{}:{}",
            dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let out = std::process::Command::new("bash")
            .arg("-c")
            .arg(&script)
            .env("PATH", path)
            .output()
            .expect("bash");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("rule=MISSING:22"),
            "port 22 must not match 2222: {stdout}"
        );
    }

    /// PR review (ORDER 101.1): the check grep was unanchored, so `22/tcp.*allow`
    /// matched a `2222/tcp ALLOW IN` row. A present check for 22 must not pass.
    #[test]
    fn network_check_port_22_ignores_2222() {
        let r = make_network_resource("22", "allow");
        let out = run_ufw_check(&r, "2222/tcp                     ALLOW IN    Anywhere");
        assert!(
            !out.status.success(),
            "2222 rule must not satisfy present port 22: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }

    /// Same anchor for `state: absent`: a 2222 rule must not count as port 22.
    #[test]
    fn network_check_absent_port_22_ignores_2222() {
        let mut r = make_network_resource("22", "allow");
        r.state = Some("absent".to_string());
        let out = run_ufw_check(&r, "2222/tcp                     ALLOW IN    Anywhere");
        assert!(
            out.status.success(),
            "2222 rule must not block absent port 22: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}
