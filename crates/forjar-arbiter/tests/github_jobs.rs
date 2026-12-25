//! The named jobs of a full run: how they are named, and what one run of them says. A run is
//! green only when every named job succeeded in it. Every name is invented.

use forjar_arbiter::github::{one_run, repo, repos, Outcome, Repo, Workflow};
use serde_json::{json, Value};

fn named(specs: &[&str]) -> Result<Vec<Repo>, String> {
    repos(&specs.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

#[test]
fn a_repository_names_its_workflow_and_at_least_one_job() {
    let got = named(&[
        "demo-org/demo-a",
        "demo-org/demo-b=full.yml#ci / test#doctests",
        "demo-org/demo-c=full.yml@clock#shard (1, 4)",
    ])
    .expect("good names");
    let of = |i: usize| got[i].workflow().cloned();
    let want = |clock, jobs: &[&str]| {
        let file = "full.yml".to_string();
        let jobs = jobs.iter().map(|j| j.to_string()).collect();
        Some(Workflow { file, clock, jobs })
    };
    assert_eq!(of(0), None);
    assert_eq!(of(1), want(false, &["ci / test", "doctests"]));
    assert_eq!(of(2), want(true, &["shard (1, 4)"]));
    let bare = named(&["demo-org/demo-a=full.yml"]).expect_err("no job");
    assert!(bare.contains("no job named"), "{bare}");
    for bad in [
        "demo-org/demo-a=",
        "demo-org/demo-a=#test",
        "demo-org/demo-a=full.yml#",
        "demo-org/demo-a=full.yml#test#",
        "demo-org/demo-a=full.yml@noon#test",
        "demo-org/demo-a=@clock#test",
        "demo-org/demo-a=../full.yml#test",
        "demo-org/demo-a=.hidden#test",
        "demo-org/demo-a=a/b.yml#test",
        "demo-org/demo-a=full.yml?x=1#test",
        "demo-org=full.yml#test",
    ] {
        assert!(named(&[bad]).is_err(), "{bad}");
    }
    let twice = named(&["demo-org/demo-a", "demo-org/demo-a=full.yml#test"]);
    assert!(twice.is_err());
    // The commands that ask about one repository take no workflow.
    assert!(repo("demo-org/demo-a=full.yml#test").is_err());
}

fn job(name: &str, conclusion: Option<&str>) -> Value {
    let status = if conclusion.is_some() {
        "completed"
    } else {
        "in_progress"
    };
    json!({"name": name, "status": status, "conclusion": conclusion,
        "completed_at": conclusion.map(|_| "2023-11-14T20:13:20Z")})
}

/// What a run says of the jobs `a` and `b`, with these jobs listed; `attempt` 0 gives none.
fn said(status: &str, attempt: u64, listed: &[Value]) -> (Outcome, bool) {
    let mut run = json!({"status": status, "head_sha": "demo-sha",
        "conclusion": (status == "completed").then_some("success"),
        "updated_at": "2023-11-14T21:13:20Z"});
    if attempt > 0 {
        run["run_attempt"] = json!(attempt);
    }
    let names = ["a".to_string(), "b".to_string()];
    let (got, named) = one_run(&run, listed, &names);
    (got.outcome, named.missing)
}

const OK: Option<&str> = Some("success");
const NO: Option<&str> = Some("failure");
const SKIP: Option<&str> = Some("skipped");
const CUT: Option<&str> = Some("cancelled");

fn both(a: Option<&str>, b: Option<&str>) -> [Value; 2] {
    [job("a", a), job("b", b)]
}

#[test]
fn a_run_is_green_only_when_every_named_job_succeeded() {
    let done = |listed: &[Value]| said("completed", 1, listed).0;
    assert_eq!(done(&both(OK, OK)), Outcome::Passed);
    assert_eq!(done(&both(OK, CUT)), Outcome::Unjudged);
    assert_eq!(done(&both(OK, SKIP)), Outcome::Unjudged);
    assert_eq!(done(&both(SKIP, Some("neutral"))), Outcome::Aside);
    assert_eq!(done(&both(OK, NO)), Outcome::Failed);
    assert_eq!(done(&both(CUT, NO)), Outcome::Failed);
    // Another job of the run neither helps nor harms.
    let mut listed = both(OK, OK).to_vec();
    listed.push(job("other", NO));
    assert_eq!(done(&listed), Outcome::Passed);
}

#[test]
fn a_failed_job_is_red_at_once_and_an_unfinished_one_is_running() {
    let going = |listed: &[Value]| said("in_progress", 1, listed).0;
    assert_eq!(going(&both(NO, None)), Outcome::Failed);
    assert_eq!(going(&both(OK, None)), Outcome::Running);
    assert_eq!(going(&both(SKIP, None)), Outcome::Running);
    // A job the run has not listed yet may still come.
    assert_eq!(going(&[job("a", OK)]), Outcome::Running);
    assert_eq!(going(&both(OK, OK)), Outcome::Passed);
}

#[test]
fn a_missing_job_is_not_judged_and_is_told() {
    let done = |listed: &[Value]| said("completed", 1, listed);
    assert_eq!(done(&[job("a", OK)]), (Outcome::Unjudged, true));
    assert_eq!(done(&[job("a", SKIP)]), (Outcome::Unjudged, true));
    // A run with no job at all, as one cancelled while it waited, says nothing of the names.
    assert_eq!(done(&[]), (Outcome::Unjudged, false));
    assert_eq!(done(&[job("a", NO)]), (Outcome::Failed, true));
    assert_eq!(done(&both(OK, OK)), (Outcome::Passed, false));
    assert!(!said("in_progress", 1, &[job("a", OK)]).1);
}

#[test]
fn an_unfinished_run_being_run_again_is_not_judged() {
    let again = |attempt, listed: &[Value]| said("in_progress", attempt, listed).0;
    assert_eq!(again(2, &both(OK, None)), Outcome::Rerun);
    assert_eq!(again(2, &[]), Outcome::Rerun);
    assert_eq!(again(2, &both(SKIP, SKIP)), Outcome::Rerun);
    // What this attempt has already judged stands.
    assert_eq!(again(2, &both(NO, None)), Outcome::Failed);
    assert_eq!(again(2, &both(OK, OK)), Outcome::Passed);
    // Without the number, it is the first attempt.
    assert_eq!(again(0, &both(OK, None)), Outcome::Running);
    assert_eq!(said("completed", 2, &both(OK, OK)).0, Outcome::Passed);
}

#[test]
fn every_job_of_a_name_counts_whatever_the_order_of_the_list() {
    let done = |listed: &[Value]| said("completed", 1, listed).0;
    for (second, want) in [(NO, Outcome::Failed), (CUT, Outcome::Unjudged)] {
        let pair = [job("a", OK), job("a", second), job("b", OK)];
        assert_eq!(done(&pair), want, "{second:?}");
        let turned = [job("a", second), job("a", OK), job("b", OK)];
        assert_eq!(done(&turned), want, "{second:?} first");
    }
    for listed in [
        [job("a", OK), job("a", None)],
        [job("a", None), job("a", OK)],
    ] {
        let with_b = [listed[0].clone(), listed[1].clone(), job("b", OK)];
        assert_eq!(said("in_progress", 1, &with_b).0, Outcome::Running);
    }
    let twice = [job("a", OK), job("a", OK), job("b", OK)];
    assert_eq!(done(&twice), Outcome::Passed);
}

#[test]
fn a_run_of_no_named_job_is_never_green() {
    for status in ["completed", "in_progress"] {
        let run = json!({"status": status, "conclusion": "success", "head_sha": "demo-sha"});
        for listed in [vec![], vec![job("a", OK)], vec![job("a", SKIP)]] {
            let (got, named) = one_run(&run, &listed, &[]);
            assert_eq!(got.outcome, Outcome::Unjudged, "{status} {listed:?}");
            assert!(!named.found && !named.missing);
        }
    }
}
