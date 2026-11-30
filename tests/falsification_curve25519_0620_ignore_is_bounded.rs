//! RUSTSEC-2026-0620: the AVX-512 backend of curve25519-dalek computes wrong
//! scalar multiplications on attacker-chosen points. Patched only in 5.1.0.
//! forjar locks 4.1.3 through `age 0.11.5 -> x25519-dalek 2.0.1`, and the
//! newest age (0.12.1) still requires x25519-dalek ^2, so no upgrade exists.
//! 4.x is affected only when built with nightly and run on an AVX-512 IFMA/VL
//! CPU; forjar pins a stable toolchain and x-only x25519 is unaffected.
//!
//! The ignore is only honest while it is bounded; this test pins it:
//!
//! * PRESENT exactly while curve25519-dalek 4.1.3 is locked.
//! * SCOPED: curve25519-dalek is reached only by x25519-dalek, and that only
//!   by age; a new dependent (ed25519, ristretto users) fails here.
//! * NOT EXPOSED: the toolchain is not nightly and no rustflag enables
//!   AVX-512 or `target-cpu=native`.
//! * IN SYNC and REMOVABLE: both files carry the identical reason, which names
//!   its removal condition, ticket and review-by date.
//!
//! Reads files only: no network, no advisory DB, no cargo subprocess.

use std::collections::BTreeSet;
use std::path::Path;

const ID: &str = "RUSTSEC-2026-0620";

fn read(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// `(name, version, dependency names)` for every `[[package]]` in the lock text.
fn parse_lock(lock: &str) -> Vec<(String, String, Vec<String>)> {
    let mut out = Vec::new();
    for block in lock.split("[[package]]").skip(1) {
        let (mut name, mut version, mut deps, mut in_deps) = (None, None, Vec::new(), false);
        for line in block.lines().map(str::trim) {
            if let Some(v) = line.strip_prefix("name = ") {
                name = Some(v.trim_matches('"').to_string());
            } else if let Some(v) = line.strip_prefix("version = ") {
                version = Some(v.trim_matches('"').to_string());
            } else if line == "dependencies = [" {
                in_deps = true;
            } else if in_deps && line == "]" {
                in_deps = false;
            } else if in_deps {
                let entry = line.trim_end_matches(',').trim_matches('"');
                if let Some(dep) = entry.split_whitespace().next() {
                    deps.push(dep.to_string());
                }
            }
        }
        out.push((
            name.expect("a [[package]] block without a name"),
            version.expect("a [[package]] block without a version"),
            deps,
        ));
    }
    out
}

fn affected_locked(lock: &str) -> bool {
    parse_lock(lock)
        .iter()
        .any(|(n, v, _)| n == "curve25519-dalek" && v.starts_with("4."))
}

fn dependents(lock: &str, krate: &str) -> BTreeSet<String> {
    parse_lock(lock)
        .into_iter()
        .filter(|(_, _, d)| d.iter().any(|x| x == krate))
        .map(|(n, _, _)| n)
        .collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn deny_reason() -> Option<String> {
    read("deny.toml")
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && l.contains(&format!("\"{ID}\"")))
        .find_map(|l| {
            l.split("reason = \"")
                .nth(1)
                .map(|r| r.split("\" }").next().unwrap_or("").to_string())
        })
}

fn audit_reason() -> Option<String> {
    read(".cargo/audit.toml")
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with(&format!("\"{ID}\"")))
        .find_map(|l| l.split(",  # ").nth(1).map(str::to_string))
}

#[test]
fn the_ignore_is_present_exactly_while_dalek_4_is_locked() {
    assert_eq!(
        affected_locked(&read("Cargo.lock")),
        deny_reason().is_some(),
        "curve25519-dalek 4.x locked vs deny.toml ignore of {ID} disagree: add the row, or delete the stale row (and its .cargo/audit.toml twin)"
    );
}

#[test]
fn dalek_is_reached_only_through_age() {
    let lock = read("Cargo.lock");
    assert_eq!(
        dependents(&lock, "curve25519-dalek"),
        set(&["x25519-dalek"])
    );
    assert_eq!(dependents(&lock, "x25519-dalek"), set(&["age"]));
}

#[test]
fn the_build_cannot_select_the_avx512_backend() {
    let toolchain = read("rust-toolchain.toml");
    assert!(
        !toolchain.contains("nightly"),
        "{ID}: 4.x selects AVX-512 only on nightly; a nightly toolchain voids this ignore"
    );
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join(".cargo/config.toml");
    let flags = std::fs::read_to_string(config).unwrap_or_default();
    for bad in ["avx512", "target-cpu=native", "curve25519_dalek_backend"] {
        assert!(!flags.contains(bad), "{ID}: .cargo/config.toml sets {bad}");
    }
}

#[test]
fn deny_and_audit_carry_the_same_reason_with_its_exit() {
    let (d, a) = (deny_reason(), audit_reason());
    assert!(d.is_some(), "deny.toml lacks {ID}");
    assert_eq!(
        d, a,
        "deny.toml and .cargo/audit.toml reasons differ for {ID}"
    );
    let r = d.unwrap_or_default();
    for needle in [
        "removed when",
        "forjar#1083",
        "audited 2026-11-30",
        "review by 2027-02-28",
    ] {
        assert!(r.contains(needle), "{ID} reason lacks `{needle}`: {r}");
    }
}

#[test]
fn the_checks_fail_on_a_doctored_lock() {
    let lock = read("Cargo.lock");
    let upgraded = lock.replace(
        "name = \"curve25519-dalek\"\nversion = \"4.",
        "name = \"curve25519-dalek\"\nversion = \"5.",
    );
    assert_ne!(upgraded, lock, "mutation did not apply");
    assert!(
        !affected_locked(&upgraded),
        "an upgrade must make the row stale"
    );
    let extra = format!(
        "{lock}\n[[package]]\nname = \"newcomer\"\nversion = \"1.0.0\"\ndependencies = [\n \"curve25519-dalek\",\n]\n"
    );
    assert_ne!(
        dependents(&extra, "curve25519-dalek"),
        set(&["x25519-dalek"])
    );
}
