//! Minimum-version apt tests, part two: absent packages, multi-arch,
//! pins and mutant detection. Helpers come from the parent module.

use super::*;

#[test]
fn an_absent_package_with_a_minimum_installs_the_candidate_and_ends_rc_0() {
    let r = run("absent", &min_script(), "", &row(PIN), false);
    assert!(r.out.status.success(), "rc must be 0: {}", stderr(&r));
    assert!(
        r.log.contains("install"),
        "apt-get install must run: {:?}",
        r.log
    );
    assert!(r.log.contains("tmux"), "{:?}", r.log);
}

#[test]
fn an_absent_package_whose_install_does_not_reach_the_minimum_fails_loud() {
    let r = run("absent-stuck", &min_script(), "", &row(PIN), true);
    assert!(!r.out.status.success(), "must fail, not converge");
    assert!(
        stderr(&r).contains("forjar: tmux"),
        "the diagnostic must name the package: {:?}",
        stderr(&r)
    );
}

#[test]
fn an_install_below_the_minimum_that_does_not_reach_it_fails_loud() {
    let r = run(
        "stuck",
        &min_script(),
        &row("3.2a-4ubuntu0.2"),
        &row("3.2a-4ubuntu0.2"),
        true,
    );
    assert!(!r.out.status.success(), "must fail, not converge");
    assert!(
        stderr(&r).contains("forjar: tmux"),
        "the diagnostic must name the package: {:?}",
        stderr(&r)
    );
}

#[test]
fn a_multi_arch_package_with_one_architecture_below_the_minimum_is_upgraded() {
    let installed = format!("{}{}", row("3.2a-4ubuntu0.2"), row("3.2a-4ubuntu0.4"));
    let r = run(
        "multiarch-below",
        &min_script(),
        &installed,
        &row(PIN),
        false,
    );
    assert!(r.out.status.success(), "{}", stderr(&r));
    assert!(
        r.log.contains("install"),
        "one arch below must install: {:?}",
        r.log
    );
}

#[test]
fn a_multi_arch_package_with_every_architecture_at_the_minimum_runs_nothing() {
    let installed = format!("{}{}", row(PIN), row(PIN));
    let r = run("multiarch-at", &min_script(), &installed, &row(PIN), false);
    assert!(r.out.status.success(), "{}", stderr(&r));
    assert!(
        installed_nothing(&r),
        "no install at the minimum: {:?}",
        r.log
    );
}

#[test]
fn a_multi_arch_package_whose_second_architecture_is_below_the_minimum_is_upgraded() {
    let installed = format!("{}{}", row(PIN), row("3.2a-4ubuntu0.2"));
    let r = run(
        "multiarch-second",
        &min_script(),
        &installed,
        &row(PIN),
        false,
    );
    assert!(r.out.status.success(), "{}", stderr(&r));
    assert!(
        r.log.contains("install"),
        "the second architecture below must install: {:?}",
        r.log
    );
}

#[test]
fn an_exact_pin_whose_absent_package_does_not_install_fails_loud() {
    let r = run("pin-absent-stuck", &pin_script(), "", &row(PIN), true);
    assert!(!r.out.status.success(), "must fail, not converge");
    assert!(
        stderr(&r).contains("forjar: tmux"),
        "the diagnostic must name the package: {:?}",
        stderr(&r)
    );
}

#[test]
fn a_latest_package_whose_absent_install_does_not_arrive_fails_loud() {
    let r = run("latest-absent-stuck", &latest_script(), "", &row(PIN), true);
    assert!(!r.out.status.success(), "must fail, not converge");
    assert!(
        stderr(&r).contains("forjar: tmux"),
        "the diagnostic must name the package: {:?}",
        stderr(&r)
    );
}

#[test]
fn a_pin_whose_version_query_fails_after_the_install_fails_loud() {
    let r = run_env(
        "pin-query-fails",
        &pin_script(),
        &row(PIN),
        &row(PIN),
        false,
        &[("QUERY_FAIL", "1")],
    );
    assert!(!r.out.status.success(), "must fail, not converge");
    assert!(
        stderr(&r).contains("forjar: tmux"),
        "the diagnostic must name the package: {:?}",
        stderr(&r)
    );
}

// Mutants: each fixed site with its guard taken off. A mutant is detected when the
// scenario that the guard protects no longer holds its spec.

fn mutate(script: &str, from: &str, to: &str) -> String {
    assert!(script.contains(from), "mutant site not found: {from}");
    script.replace(from, to)
}

/// The pre-check `dpkg -l` already sends an absent package to the install, so the
/// "no `ii` record in the version query" guard is what a readable-but-empty query relies
/// on: `dpkg -l` says installed, the query prints nothing, and the install must still run.
#[test]
fn a_minimum_whose_version_query_is_empty_is_reinstalled_not_trusted() {
    let r = run_env(
        "query-empty",
        &min_script(),
        &row("3.2a-4ubuntu0.4"),
        &row(PIN),
        false,
        &[("QUERY_FAIL", "1")],
    );
    assert!(
        r.log.contains("install"),
        "the install must run: {:?}",
        r.log
    );
}

#[test]
fn mutant_no_empty_query_check_on_the_minimum_is_detected() {
    let m = mutate(
        &min_script(),
        "if [ \"$installed\" = \"0\" ] || [ \"$ok\" = \"0\" ]; then NEED_INSTALL=1; fi",
        "if [ \"$ok\" = \"0\" ]; then NEED_INSTALL=1; fi",
    );
    let r = run_env(
        "m-empty-query",
        &m,
        &row("3.2a-4ubuntu0.4"),
        &row(PIN),
        false,
        &[("QUERY_FAIL", "1")],
    );
    assert!(
        !r.log.contains("install"),
        "the query-empty test must catch this mutant (it installs nothing): {:?}",
        r.log
    );
}

#[test]
fn mutant_no_minimum_check_after_install_is_detected() {
    let m = mutate(
        &min_script(),
        "if [ \"$installed\" = \"0\" ] || [ \"$ok\" = \"0\" ]; then echo",
        "if [ \"$installed\" = \"0\" ]; then echo",
    );
    let r = run(
        "m-post-min",
        &m,
        &row("3.2a-4ubuntu0.2"),
        &row("3.2a-4ubuntu0.2"),
        true,
    );
    assert!(
        (r.out.status.success() || !stderr(&r).contains("forjar: tmux")),
        "the stuck-install test must catch this mutant: {:?}",
        stderr(&r)
    );
}

#[test]
fn mutant_pin_query_without_guard_is_detected() {
    let m = mutate(
        &pin_script(),
        "dpkg-query -W -f='${Version}' \"$pkg\" 2>/dev/null || true)\"",
        "dpkg-query -W -f='${Version}' \"$pkg\" 2>/dev/null)\"",
    );
    let r = run_env(
        "m-pin-query",
        &m,
        &row(PIN),
        &row(PIN),
        false,
        &[("QUERY_FAIL", "1")],
    );
    assert!(
        (r.out.status.success() || !stderr(&r).contains("forjar: tmux")),
        "the query-failure test must catch this mutant: {:?}",
        stderr(&r)
    );
}

#[test]
fn mutant_postcondition_without_named_diagnostic_is_detected() {
    let from = "if ! dpkg -l \"$pkg\" 2>/dev/null | grep '^[hi]i ' >/dev/null; then echo \"forjar: $pkg is not installed\" >&2; exit 1; fi";
    let to = "dpkg -l \"$pkg\" 2>/dev/null | grep '^[hi]i ' >/dev/null";
    for (name, script) in [
        ("m-post-present", min_script()),
        ("m-post-latest", latest_script()),
    ] {
        let m = mutate(&script, from, to);
        let r = run(name, &m, "", &row(PIN), true);
        assert!(
            (r.out.status.success() || !stderr(&r).contains("forjar: tmux")),
            "{name}: the absent-install test must catch this mutant: {:?}",
            stderr(&r)
        );
    }
}

/// Mutant: the format loses its `\n`, so the real tool prints every architecture on one line.
/// The stub renders that same single line, so the multi-arch test sees a spec violation.
#[test]
fn mutant_version_query_without_newline_is_detected() {
    let m = mutate(
        &min_script(),
        "${db:Status-Abbrev} ${Version}\\n",
        "${db:Status-Abbrev} ${Version}",
    );
    let r = run(
        "m-no-newline",
        &m,
        &format!("{}{}", row("3.2a-4ubuntu0.2"), row("3.2a-4ubuntu0.4")),
        &row(PIN),
        false,
    );
    assert!(
        !(r.out.status.success() && r.log.contains("install")),
        "the multi-arch test must catch this mutant: {:?}",
        r.log
    );
}

/// Mutant: the status field is dropped, so every record reads as not installed and a host at
/// the minimum is reinstalled. The at-minimum test must catch it.
#[test]
fn mutant_version_query_without_status_is_detected() {
    let m = mutate(
        &min_script(),
        "${db:Status-Abbrev} ${Version}\\n",
        "${Version}\\n",
    );
    let r = run("m-no-status", &m, &row(PIN), &row(PIN), false);
    assert!(
        r.log.contains("install"),
        "the at-minimum test must catch this mutant (it installs): {:?}",
        r.log
    );
}

/// Mutant: the loop stops after the first installed architecture. A host whose first arch is
/// at the minimum and whose second is below must still be upgraded; this mutant does not.
#[test]
fn mutant_first_architecture_only_is_detected() {
    let m = mutate(
        &min_script(),
        "while read -r st v; do\n",
        "while read -r st v; do\nif [ \"$installed\" = 1 ]; then break; fi\n",
    );
    let r = run(
        "m-first-arch",
        &m,
        &format!("{}{}", row(PIN), row("3.2a-4ubuntu0.2")),
        &row(PIN),
        false,
    );
    assert!(
        !r.log.contains("install"),
        "the second-architecture test must catch this mutant (it installs nothing): {:?}",
        r.log
    );
}

#[test]
fn the_generated_apt_scripts_survive_the_bashrs_gate() {
    let mut absent = make_apt_resource(&["tmux"]);
    absent.state = Some("absent".to_string());
    for script in [
        min_script(),
        pin_script(),
        latest_script(),
        apply_script(&absent),
    ] {
        crate::core::purifier::validate_script(&script)
            .unwrap_or_else(|e| panic!("bashrs refused a generated apt script: {e}\n{script}"));
    }
}

/// `dpkg -l` that is still printing its second architecture after the first one matched. A
/// `grep -q` has left by then, and under pipefail the package would count as absent.
#[test]
fn a_slow_second_architecture_does_not_make_the_package_absent() {
    let two = format!("{}{}", row(PIN), row(PIN));
    let slow = [("SLOW", "0.2")];
    let r = run_env("slow-min", &min_script(), &two, &two, false, &slow);
    assert!(r.out.status.success(), "{}", stderr(&r));
    assert!(installed_nothing(&r), "no install: {:?}", r.log);

    let r = run_env("slow-latest", &latest_script(), &two, &two, false, &slow);
    assert!(r.out.status.success(), "{}", stderr(&r));

    let mut absent = make_apt_resource(&["tmux"]);
    absent.state = Some("absent".to_string());
    let r = run_env(
        "slow-absent",
        &apply_script(&absent),
        &two,
        &two,
        false,
        &slow,
    );
    assert!(r.out.status.success(), "{}", stderr(&r));
    assert!(r.log.contains("remove"), "it must be removed: {:?}", r.log);
}
