//! Gate T's one waiver: the eleven unticketed PRs of v1.34.2, by operator ruling.
//!
//! Ruling (operator, verbatim, relayed by arbiter-cop 2026-11-30T17:51Z):
//! Question: forjar main red, Gate T, 11 PRs in v1.34.2 name no ticket.
//! Answer: "Waive v1.34.2 only".
//!
//! The waiver is pinned in scripts/dogfood/lib/waiver.sh, not only declared in
//! the ledger. These cases show it waives v1.34.2's exact set and NOTHING
//! else: another release, another PR, an extra PR, a stale PR, a second entry,
//! or a ledger edit that widens it, each stays red.

#[path = "release_goal_fixture/mod.rs"]
mod fx;
use fx::*;
use std::process::Command;

const ELEVEN: &str = "1026, 1087, 1091, 1094, 1218, 1219, 1248, 1250, 1251, 1252, 1255";
const ELEVEN_HASH: &str = "#1026 #1087 #1091 #1094 #1218 #1219 #1248 #1250 #1251 #1252 #1255";
const RULING: &str = r#"OPERATOR, verbatim. Answer: \"Waive v1.34.2 only\""#;

/// A ledger JSON (as lib/releases.awk emits it) with rows for v1.34.2 and
/// v1.34.3 and the given `gate_t_waivers` value (raw JSON), or none.
fn ledger(waivers: Option<&str>) -> String {
    let w = waivers.map_or(String::new(), |w| format!(r#","gate_t_waivers":{w}"#));
    format!(
        r#"{{"releases":[{{"tag":"v1.34.2","prs":[],"tickets":[]}},{{"tag":"v1.34.3","prs":[],"tickets":[]}}]{w}}}"#
    )
}

fn entry(tag: &str, prs: &str, ruling: &str) -> String {
    format!(r#"[{{"tag":"{tag}","unticketed_prs":[{prs}],"ruling":"{ruling}"}}]"#)
}

fn the_waiver() -> String {
    entry("v1.34.2", ELEVEN, RULING)
}

/// Source lib/waiver.sh, load the waiver from `json`, then ask whether window
/// `tag` with unticketed set `unticketed` is waived. Exit 0 = waived, 1 = not
/// waived (the caller fails as before), and a `GATE T FAIL` line = red.
fn waived(json: &str, tag: &str, unticketed: &str) -> Run {
    let lib = format!(
        "{}/scripts/dogfood/lib/waiver.sh",
        env!("CARGO_MANIFEST_DIR")
    );
    let out = Command::new("bash")
        .args([
            "-c",
            r#"set -euo pipefail
fail() { echo "GATE T FAIL $1"; exit 1; }
. "$1"
DOGFOOD_RELEASES="$2"
gate_t_waiver_load
if gate_t_waived "$3" "$4"; then echo WAIVED-EXIT-0; else echo NOT-WAIVED; exit 1; fi"#,
            "bash",
            &lib,
            json,
            tag,
            unticketed,
        ])
        .output()
        .expect("bash must run");
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Run {
        code: out.status.code().unwrap_or(-1),
        text,
    }
}

fn assert_waived(r: &Run, why: &str) {
    assert_eq!(r.code, 0, "{why}:\n{}", r.text);
    r.assert_says("WAIVED-EXIT-0");
    r.assert_says("Waive v1.34.2 only");
}

fn assert_not_waived(r: &Run, why: &str) {
    assert_ne!(r.code, 0, "{why}:\n{}", r.text);
    assert!(
        r.text.contains("NOT-WAIVED") || r.text.contains("GATE T FAIL"),
        "{why}: neither a refusal nor a red verdict:\n{}",
        r.text
    );
    assert!(!r.text.contains("WAIVED-EXIT-0"), "{why}:\n{}", r.text);
}

#[test]
fn v1342_with_exactly_the_eleven_prs_is_waived_citing_the_ruling() {
    let r = waived(&ledger(Some(&the_waiver())), "v1.34.2", ELEVEN_HASH);
    assert_waived(&r, "the ruled waiver must cover v1.34.2's eleven PRs");
    r.assert_says("GATE T v1.34.2 WAIVED");
    // Order of the measured set does not matter.
    let r = waived(
        &ledger(Some(&the_waiver())),
        "v1.34.2",
        "#1255 #1026 #1252 #1087 #1251 #1091 #1250 #1094 #1248 #1218 #1219",
    );
    assert_waived(&r, "the measured set in another order is the same set");
}

#[test]
fn any_other_release_is_not_waived() {
    for tag in [
        "v1.34.1", "v1.34.3", "v1.35.0", "v0.0.1", "v1.34.20", "v1.34",
    ] {
        let r = waived(&ledger(Some(&the_waiver())), tag, ELEVEN_HASH);
        assert_not_waived(&r, &format!("{tag} is not the ruled release"));
    }
}

#[test]
fn a_pr_outside_the_eleven_is_red_in_v1342() {
    let r = waived(
        &ledger(Some(&the_waiver())),
        "v1.34.2",
        &format!("{ELEVEN_HASH} #1300"),
    );
    r.assert_red("a twelfth unticketed PR is not waived");
    r.assert_says("1300");
    let r = waived(&ledger(Some(&the_waiver())), "v1.34.2", "#1300");
    r.assert_red("another PR alone is not waived");
}

#[test]
fn a_stale_waiver_is_red() {
    // One of the eleven now names a ticket: the waiver no longer states a fact.
    let ten = "#1026 #1087 #1091 #1094 #1218 #1219 #1248 #1250 #1251 #1252";
    let r = waived(&ledger(Some(&the_waiver())), "v1.34.2", ten);
    r.assert_red("a waived PR that is now ticketed makes the waiver false");
    let r = waived(&ledger(Some(&the_waiver())), "v1.34.2", "");
    r.assert_red("every PR ticketed: the waiver is stale");
}

#[test]
fn no_declared_waiver_waives_nothing() {
    for json in [ledger(None), ledger(Some("[]"))] {
        let r = waived(&json, "v1.34.2", ELEVEN_HASH);
        assert_not_waived(&r, "without the ledger entry v1.34.2 stays red");
        assert!(r.text.contains("NOT-WAIVED"), "{}", r.text);
    }
}

#[test]
fn a_ledger_cannot_widen_the_waiver() {
    let cases: Vec<(String, &str)> = vec![
        (entry("v1.34.3", ELEVEN, RULING), "another release"),
        (entry("v1.34.1", ELEVEN, RULING), "an earlier release"),
        (
            entry("v1.34.2", &format!("{ELEVEN}, 1300"), RULING),
            "an added PR",
        ),
        (
            entry(
                "v1.34.2",
                "1026, 1087, 1091, 1094, 1218, 1219, 1248, 1250, 1251, 1252",
                RULING,
            ),
            "a removed PR",
        ),
        (entry("v1.34.2", ELEVEN, ""), "no ruling cited"),
        (
            entry("v1.34.2", ELEVEN, "waive it"),
            "a ruling that does not quote the answer",
        ),
        (
            format!(
                "[{},{}]",
                the_waiver().trim_matches(['[', ']']),
                entry("v1.34.3", ELEVEN, RULING).trim_matches(['[', ']'])
            ),
            "a second entry",
        ),
        (r#"{"tag":"v1.34.2"}"#.to_string(), "not a list"),
        (
            format!(r#"[{{"tag":"v1.34.2","unticketed_prs":"{ELEVEN}","ruling":"{RULING}"}}]"#),
            "PRs that are not a number list",
        ),
    ];
    for (w, why) in cases {
        let r = waived(&ledger(Some(&w)), "v1.34.2", ELEVEN_HASH);
        r.assert_red(why);
        r.assert_says("gate_t_waivers");
    }
}

#[test]
fn a_waiver_for_a_release_the_ledger_lacks_is_red() {
    let json = format!(r#"{{"releases":[],"gate_t_waivers":{}}}"#, the_waiver());
    let r = waived(&json, "v1.34.2", ELEVEN_HASH);
    r.assert_red("no v1.34.2 row");
    r.assert_says("does not declare");
}

/// End to end through tagged.sh: a fixture whose v0.0.1 holds an unticketed
/// PR stays red whatever waiver its ledger declares.
fn fixture_with(waivers: &'static str) -> Run {
    let fx = fixture(Case {
        shipped_branch: "the-shipped-work",
        aliases: waivers,
        ..Case::default()
    });
    run(&fx, AN_HOUR)
}

#[test]
fn gate_t_still_fails_for_another_release_end_to_end() {
    let r = fixture_with("");
    r.assert_red("no waiver: #10 is unticketed");
    r.assert_says("name no roadmap ticket");

    let r = fixture_with(
        "gate_t_waivers:\n  - tag: v0.0.1\n    unticketed_prs: [10]\n    ruling: 'OPERATOR: \"Waive v1.34.2 only\"'\n",
    );
    r.assert_red("a waiver naming v0.0.1 is not the ruled one");
    r.assert_says("the only waiver ruled is v1.34.2");

    let r = fixture_with(
        "gate_t_waivers:\n  - tag: v1.34.2\n    unticketed_prs: [1026, 1087, 1091, 1094, 1218, 1219, 1248, 1250, 1251, 1252, 1255]\n    ruling: 'OPERATOR: \"Waive v1.34.2 only\"'\n",
    );
    r.assert_red("the ruled waiver names v1.34.2, which this ledger has no row for");
    assert!(!r.text.contains("WAIVED"), "{}", r.text);
}

/// The ledger at HEAD of this repository declares exactly the ruled waiver.
#[test]
fn the_repository_ledger_declares_exactly_the_ruled_waiver() {
    let root = env!("CARGO_MANIFEST_DIR");
    let out = Command::new("awk")
        .args([
            "-f",
            "scripts/dogfood/lib/releases.awk",
            "docs/roadmaps/releases.yaml",
        ])
        .current_dir(root)
        .output()
        .expect("awk must run");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = String::from_utf8_lossy(&out.stdout).into_owned();
    let r = waived(&json, "v1.34.2", ELEVEN_HASH);
    assert_waived(&r, "the repository's ledger must load as the ruled waiver");
    let r = waived(&json, "v1.34.1", ELEVEN_HASH);
    assert_not_waived(&r, "and nothing else");
}
