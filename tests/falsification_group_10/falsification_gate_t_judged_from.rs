//! forjar#1696: gate T judges releases from one start version on and prints the
//! older ones as history. These cases run the SHIPPED start version.

use super::release_goal_fixture as fx;
use fx::*;

const LIB: &str = "scripts/dogfood/lib/history.sh";
const LEDGER: &str = "docs/roadmaps/releases.yaml";
const BAD: &str = "no-ticket";
const REAL_LIB: &str = include_str!("../../scripts/dogfood/lib/history.sh");

fn record(fx: &Fixture) {
    git(&fx.root, &["add", "-A"]);
    git(&fx.root, &["commit", "-qm", "planted"]);
    git(&fx.root, &["push", "-q", "origin", "main", "--tags"]);
}

/// The green fixture with its one release renamed to `ver`, PR #10 (from
/// `branch`) in it, and the next goal renamed to v9.0.0.
fn planted(ver: &str, branch: &'static str) -> Fixture {
    let fx = fixture(Case {
        version: "9.0.0",
        shipped_branch: branch,
        ..Case::default()
    });
    write(&fx.root, LIB, REAL_LIB);
    git(&fx.root, &["tag", "-a", "-m", ver, ver, "v0.0.1^{commit}"]);
    git(&fx.root, &["tag", "-d", FLOOR]);
    let tag = format!("refs/tags/{ver}");
    let at: [&str; 3] = ["for-each-ref", "--format=%(creatordate:unix)", &tag];
    let cut: i64 = stdout_of(&git(&fx.root, &at)).parse().expect("an epoch");
    for file in [
        LEDGER,
        "docs/roadmaps/roadmap.yaml",
        "docs/audits/dogfood-0.0.1-receipt.md",
        "docs/audits/crux-0.0.1.md",
    ] {
        let text = read(&fx, file)
            .replace(FLOOR, ver)
            .replace("0.0.1", &ver[1..])
            .replace(NEXT, "v9.0.0")
            .replace(&iso(fx.cut), &iso(cut))
            .replace(&iso(fx.cut + 2 * 86400), &iso(cut + 2 * 86400));
        write(&fx.root, &file.replace("0.0.1", &ver[1..]), &text);
    }
    record(&fx);
    fx
}

#[test]
fn an_unticketed_pr_in_a_judged_release_is_red() {
    // v1.100.0 sorts BELOW v1.39.0 as text and above it as a version.
    for ver in ["v1.39.0", "v1.40.0", "v1.100.0"] {
        let r = run(&planted(ver, BAD), AN_HOUR);
        r.assert_red(&format!("{ver} is judged"));
        r.assert_says(&format!("{ver}: PR(s) #10 name no roadmap ticket"));
    }
}

#[test]
fn the_same_fault_below_the_start_version_is_history_and_not_red() {
    // v1.4.0 sorts ABOVE v1.39.0 as text and below it as a version.
    for ver in ["v1.38.0", "v1.4.0"] {
        let r = run(&planted(ver, BAD), AN_HOUR);
        r.assert_green(&format!("{ver} is history"));
        r.assert_says(&format!("HISTORY {ver} fault: PR(s) name no roadmap"));
        r.assert_says("1 PR(s) name no ticket");
        r.assert_says("1 with faults");
        assert!(!r.text.contains(&format!("T {ver} cut")), "{}", r.text);
    }
}

#[test]
fn history_names_a_missing_receipt_and_a_release_with_no_row() {
    let fx = planted("v1.38.0", "PMAT-901-the-shipped-work");
    run(&fx, AN_HOUR).assert_says("not judged, 0 with faults");
    git(
        &fx.root,
        &["rm", "-q", "docs/audits/dogfood-1.38.0-receipt.md"],
    );
    record(&fx);
    let r = run(&fx, AN_HOUR);
    r.assert_green("v1.38.0 is history");
    r.assert_says("receipts MISSING or faulty, cookbook not required");
    let other = read(&fx, LEDGER).replace("- tag: v1.38.0", "- tag: v0.0.0");
    write(&fx.root, LEDGER, &other);
    record(&fx);
    run(&fx, AN_HOUR).assert_says("HISTORY v1.38.0 fault: no row");
}

#[test]
fn the_start_version_is_never_taken_from_the_environment_or_guessed() {
    let fx = planted("v1.39.0", BAD);
    let out = std::process::Command::new("bash")
        .arg("scripts/dogfood/tagged.sh")
        .current_dir(&fx.root)
        .env("GH", &fx.gh)
        .env("DOGFOOD_JUDGED_FROM", "v9.9.9")
        .output()
        .expect("bash must run");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("GATE T FAIL v1.39.0: PR(s) #10"), "{text}");
    let at = "\nDOGFOOD_JUDGED_FROM=";
    let bad = |v: &str| format!("{at}{v}");
    for with in [bad(" #"), bad("latest #"), bad("v1.39 #"), "\n#".into()] {
        write(&fx.root, LIB, &REAL_LIB.replace(at, &with));
        let r = run(&fx, AN_HOUR);
        r.assert_red(&format!("{with:?} names no version"));
        r.assert_says("UNMEASURED");
    }
}

#[test]
fn history_never_hides_a_check_that_could_not_measure() {
    let mut fx = planted("v1.38.0", "PMAT-901-the-shipped-work");
    let text = read(&fx, LEDGER)
        .replace("\nreleases:", "\ncookbook_floor: v1.38.0\nreleases:")
        .replace("\nnext:", "\n    cookbook: 1111111111\nnext:");
    write(&fx.root, LEDGER, &text);
    record(&fx);
    let r = run(&fx, AN_HOUR);
    r.assert_red("GitHub gives no Cargo.toml");
    r.assert_says("UNMEASURED");
    let lock = |v: &str| format!("[[package]]\nname = \"forjar\"\nversion = \"{v}\"\n");
    let cargo = "[dependencies]\nforjar = \"1.32\"\n";
    fx.cookbook_files(cargo, &lock("1.38.0"));
    run(&fx, AN_HOUR).assert_says("locks 1.38.0 ok");
    fx.cookbook_files(cargo, &lock("1.33.0"));
    let r = run(&fx, AN_HOUR);
    r.assert_green("an old lock is a fault of history");
    r.assert_says("LOCKS forjar 1.33.0");
    r.assert_says("cookbook MISSING or faulty");
    let gate = "scripts/dogfood/tagged.sh";
    let head = "\nreceipts_of_release() {\n";
    let dies = read(&fx, gate).replace(head, &format!("{head}  false\n"));
    write(&fx.root, gate, &dies);
    let r = run(&fx, AN_HOUR);
    r.assert_red("a check that dies has no verdict");
    r.assert_says("receipts_of_release exited 1 with no verdict");
}
