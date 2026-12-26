//! FJ-008/081: Systemd service resource handler.
//!
//! Generates shell scripts for systemd service management.
//! Includes runtime systemd detection (FJ-081) — gracefully skips
//! when systemctl is unavailable (e.g. inside containers without systemd).

use crate::core::shell_escape::sh_squote;
use crate::core::types::Resource;
use crate::resources::{service_exec, verdict};

/// FJ-2720: the CHECK-path systemd guard, which exits 2 = NOT APPLICABLE.
///
/// The apply-path guard exits 0 ("nothing to converge here, carry on"). The
/// check path must not reuse that: `check` reads the exit code as the verdict,
/// so exiting 0 on a host with no systemd claims every service resource is
/// converged — the same unconditional-success shape this release removes, just
/// scoped to containers. Exit 2 is mapped to SKIP by `cli::check`, which is the
/// honest answer: forjar cannot observe systemd state on a host without
/// systemd, and that is neither a pass nor a failure.
const SYSTEMD_CHECK_GUARD: &str = "\
if ! command -v systemctl >/dev/null 2>&1; then\n  \
  echo 'FORJAR_SKIP: systemctl not found - service state is not observable here'\n  \
  exit 2\n\
fi";

/// Shell preamble that detects systemd availability.
/// If systemctl is not found, prints a warning and exits 0 (skip).
const SYSTEMD_GUARD: &str = "\
if ! command -v systemctl >/dev/null 2>&1; then\n  \
  echo 'FORJAR_WARN: systemctl not found - skipping service resource (no systemd)'\n  \
  exit 0\n\
fi";

/// PMAT-708: the shell condition "this unit is stopped".
///
/// `! systemctl is-active` is NOT that condition. `is-active` exits 0 only for
/// `active` and `reloading`, so its negation is also true for `activating` and
/// `deactivating`. A `Restart=always` unit between runs sits in `activating`
/// (SubState `auto-restart`); on yoga, 2026-10-14, the apply skipped the stop,
/// disabled the unit, recorded converged, and the unit was running a job ten
/// seconds later. Stopped means `ActiveState` is `inactive` or `failed`, which
/// is also what systemd reports for a unit with no unit file.
fn is_stopped(n: &str) -> String {
    format!(
        "case \"$(systemctl show -p ActiveState --value {n} 2>/dev/null)\" in inactive|failed) true ;; *) false ;; esac"
    )
}

/// PMAT-708: converge a unit to stopped, and fail if it did not get there.
///
/// The stop is gated on [`is_stopped`], not on `is-active`, so a unit that is
/// `activating`, `active`, `reloading` or `deactivating` is stopped, and an
/// inactive or unloaded one (whose `systemctl stop` exits 5) is left alone,
/// which keeps a second apply a no-op success. After the stop the state is
/// read again: a unit something re-activates (a socket, a timer) has not
/// converged, and recording it converged is the defect.
fn stop_lines(n: &str) -> String {
    let stopped = is_stopped(n);
    format!(
        "if ! {stopped}; then\n  \
           systemctl stop {n}\n  \
           if ! {stopped}; then\n    \
             printf 'FORJAR_ERROR: %s is %s after systemctl stop\\n' {n} \"$(systemctl show -p ActiveState --value {n} 2>/dev/null)\" >&2\n    \
             exit 1\n  \
           fi\n\
         fi"
    )
}

/// #663: the activity `state:` manages. `running` and `stopped` set it;
/// `enabled` and `disabled` manage boot enablement only and leave activity as
/// found (docs/book/src/03-resources.md, "Service States"). `None` means the
/// check asks no activity question, because the apply changes none.
fn wants_active(state: &str) -> Option<bool> {
    match state {
        "running" => Some(true),
        "stopped" => Some(false),
        _ => None,
    }
}

/// #663: whether the unit must be enabled on boot. `state: enabled|disabled`
/// IS the enablement; otherwise it is `enabled:` (default true). An explicit
/// `enabled:` that contradicts the state is refused by validation, so the
/// state winning here never overrides a declaration that got through.
pub(crate) fn wants_enabled(resource: &Resource) -> bool {
    match resource.state.as_deref() {
        Some("enabled") => true,
        Some("disabled") => false,
        _ => resource.enabled.unwrap_or(true),
    }
}

/// Generate shell to check service state.
pub fn check_script(resource: &Resource) -> String {
    let name = resource.name.as_deref().unwrap_or("unknown");
    let n = sh_squote(name);
    // The check must assert the state `apply_script` converges TO, not a fixed
    // "active and enabled". A service declared `state: stopped` is converged
    // when it is NOT running; asserting the opposite would turn a correct host
    // into a permanent check failure.
    let state = resource.state.as_deref().unwrap_or("running");
    let enabled = wants_enabled(resource);

    let active = match wants_active(state) {
        Some(false) => Some(verdict::assert_that(
            &is_stopped(&n),
            &format!("inactive:{name}"),
            &format!("active:{name}"),
        )),
        Some(true) => Some(verdict::assert_that(
            &format!("systemctl is-active --quiet {n} 2>/dev/null"),
            &format!("active:{name}"),
            &format!("inactive:{name}"),
        )),
        None => None,
    };

    let enablement = if enabled {
        verdict::assert_that(
            &format!("systemctl is-enabled --quiet {n} 2>/dev/null"),
            &format!("enabled:{name}"),
            &format!("disabled:{name}"),
        )
    } else {
        verdict::assert_that(
            &format!("! systemctl is-enabled --quiet {n} 2>/dev/null"),
            &format!("disabled:{name}"),
            &format!("enabled:{name}"),
        )
    };

    // Exit 2 (not applicable) rather than 0. A container without systemd
    // cannot show that a service is converged, and saying "pass" there is the
    // defect this release exists to remove; saying "fail" would break every
    // service resource in container CI. `check` maps 2 to skip.
    // PMAT-560: what the loaded unit EXECUTES, once declared. Presence was
    // the only question for five months; see `service_exec`.
    let mut assertions: Vec<String> = active.into_iter().chain([enablement]).collect();
    assertions.extend(service_exec::assertions(resource, name));
    format!(
        "{SYSTEMD_CHECK_GUARD}\n{}",
        verdict::check_script_from(&assertions)
    )
}

/// Generate shell to converge service to desired state.
pub fn apply_script(resource: &Resource) -> String {
    let name = resource.name.as_deref().unwrap_or("unknown");
    let n = sh_squote(name);
    let state = resource.state.as_deref().unwrap_or("running");
    let enabled = wants_enabled(resource);

    let mut lines = vec!["set -euo pipefail".to_string(), SYSTEMD_GUARD.to_string()];

    match wants_active(state) {
        Some(true) => {
            lines.push(format!(
                "if ! systemctl is-active --quiet {n}; then\n  systemctl start {n}\nfi"
            ));
        }
        Some(false) => {
            lines.push(stop_lines(&sh_squote(name)));
        }
        None => {}
    }

    if enabled {
        lines.push(format!(
            "if ! systemctl is-enabled --quiet {n}; then\n  systemctl enable {n}\nfi"
        ));
    } else {
        lines.push(format!(
            "if systemctl is-enabled --quiet {n}; then\n  systemctl disable {n}\nfi"
        ));
    }

    // Reload if needed (after config changes), only when declared running:
    // `systemctl reload-or-restart` starts an inactive unit (forjar#900).
    if !resource.restart_on.is_empty() && wants_active(state) == Some(true) {
        lines.push(format!("systemctl reload-or-restart {n}"));
    }

    // PMAT-560: a unit that is up and enabled but runs the wrong program is
    // not converged; the apply fails rather than reporting it so.
    lines.extend(service_exec::apply_tail(resource, name));

    lines.join("\n")
}

/// Generate shell to query service state (for hashing).
pub fn state_query_script(resource: &Resource) -> String {
    let name = resource.name.as_deref().unwrap_or("unknown");
    let n = sh_squote(name);
    format!(
        "{SYSTEMD_GUARD}\n\
         echo \"active=$(systemctl is-active {n} 2>/dev/null || echo 'unknown')\"\n\
         echo \"enabled=$(systemctl is-enabled {n} 2>/dev/null || echo 'unknown')\"{}",
        service_exec::query_lines(resource, name)
    )
}
