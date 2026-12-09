//! Unit tests for `src/cli/pool.rs` (`forjar pool plan`, #894).

use super::pool::run_plan;
use crate::core::error::ErrorClass;
use crate::core::pool_plan::Caps;
use std::io::Cursor;

const CAPS: Caps = Caps {
    max_seats: 4,
    max_seats_per_labels: 2,
    max_launch_per_tick: 2,
    max_age_secs: 12 * 3600,
    idle_retire_secs: 600,
};

fn run(caps: &Caps, input: &str) -> (Result<(), crate::core::error::ForjarError>, String) {
    let mut out = Vec::new();
    let res = run_plan(caps, &mut Cursor::new(input.as_bytes().to_vec()), &mut out);
    (res, String::from_utf8(out).expect("utf8 output"))
}

#[test]
fn queued_job_with_no_seat_plans_one_launch() {
    let input = r#"{"queue":[{"labels":"Linux,X64","queued":1,"oldest_age_secs":400}],"seats":[]}"#;
    let (res, out) = run(&CAPS, input);
    res.expect("plan succeeds");
    let v: serde_json::Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v[0]["action"], "launch");
    assert_eq!(v[0]["labels"], "linux,x64");
    assert_eq!(v[0]["count"], 1);
}

#[test]
fn idle_seat_past_idle_limit_with_empty_queue_plans_retire() {
    let input = r#"{"queue":[],"seats":[{"id":"s1","labels":"linux","state":"idle","age_secs":100,"idle_secs":900}]}"#;
    let (res, out) = run(&CAPS, input);
    res.expect("plan succeeds");
    let v: serde_json::Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v[0]["action"], "retire");
    assert_eq!(v[0]["seat"], "s1");
}

#[test]
fn empty_snapshot_plans_nothing() {
    let (res, out) = run(&CAPS, r#"{"queue":[],"seats":[]}"#);
    res.expect("plan succeeds");
    let v: serde_json::Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v[0]["action"], "nothing");
}

#[test]
fn unknown_snapshot_key_is_rejected_by_name() {
    let (res, out) = run(&CAPS, r#"{"queue":[],"seats":[],"bogus_key":1}"#);
    let err = res.expect_err("unknown key must fail");
    assert_eq!(err.class(), ErrorClass::Validation);
    assert!(err.to_string().contains("bogus_key"), "{err}");
    assert!(out.is_empty(), "nothing printed on failure");
}

#[test]
fn malformed_json_is_validation_not_panic() {
    let (res, _) = run(&CAPS, "not json");
    assert_eq!(res.expect_err("bad json").class(), ErrorClass::Validation);
}

#[test]
fn duplicate_seat_id_is_validation_and_prints_nothing() {
    let seat = r#"{"id":"s1","labels":"linux","state":"busy","age_secs":1,"idle_secs":0}"#;
    let input = format!(r#"{{"queue":[],"seats":[{seat},{seat}]}}"#);
    let (res, out) = run(&CAPS, &input);
    let err = res.expect_err("duplicate seat");
    assert_eq!(err.class(), ErrorClass::Validation);
    assert!(err.to_string().contains("duplicate seat id: s1"), "{err}");
    assert!(out.is_empty());
}

// --- flag mapping, defaults, dispatch (R412 round 1) ---

use super::commands::{Commands, PoolCmd};
use super::pool::dispatch_pool_with;

#[derive(clap::Parser)]
#[command(name = "forjar")]
struct TestCli {
    #[command(subcommand)]
    cmd: Commands,
}

/// Parse `forjar pool plan <flags>` through the real `Commands` enum. The enum's
/// parser frames exceed a default test-thread stack, so parse on 16 MiB (as other
/// cli tests do).
fn parse_pool(flags: &[&str]) -> PoolCmd {
    let mut argv: Vec<String> = ["forjar", "pool", "plan"].map(String::from).to_vec();
    argv.extend(flags.iter().map(|s| s.to_string()));
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let cli = <TestCli as clap::Parser>::try_parse_from(argv).expect("clap parse");
            let Commands::Pool(cmd) = cli.cmd else {
                panic!("not a pool command");
            };
            cmd
        })
        .expect("spawn")
        .join()
        .expect("join")
}

fn dispatch(flags: &[&str], input: &str) -> (Result<(), crate::core::error::ForjarError>, String) {
    let mut out = Vec::new();
    let res = dispatch_pool_with(
        parse_pool(flags),
        &mut Cursor::new(input.as_bytes().to_vec()),
        &mut out,
    );
    (res, String::from_utf8(out).expect("utf8 output"))
}

const TWO_LABELS: &str = r#"{"queue":[
  {"labels":"a","queued":5,"oldest_age_secs":400},
  {"labels":"b","queued":5,"oldest_age_secs":400}],"seats":[]}"#;

fn launches(out: &str) -> Vec<(String, u64)> {
    let v: serde_json::Value = serde_json::from_str(out).expect("json");
    v.as_array()
        .expect("array")
        .iter()
        .map(|a| {
            (
                a["labels"].as_str().unwrap().to_string(),
                a["count"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn each_cap_flag_reaches_its_own_caps_field() {
    // max_seats=3, per_labels=2: a gets 2, b gets the 1 seat of pool room left.
    // A swap of the two flags would give a=2, b=0 (blocked), so this pins the mapping.
    let flags = [
        "--max-seats",
        "3",
        "--max-seats-per-labels",
        "2",
        "--max-launch-per-tick",
        "10",
    ];
    let (res, out) = dispatch(&flags, TWO_LABELS);
    res.expect("plan succeeds");
    assert_eq!(launches(&out), vec![("a".into(), 2), ("b".into(), 1)]);
}

#[test]
fn max_launch_per_tick_flag_limits_the_whole_tick() {
    let flags = [
        "--max-seats",
        "9",
        "--max-seats-per-labels",
        "9",
        "--max-launch-per-tick",
        "1",
    ];
    let (res, out) = dispatch(&flags, TWO_LABELS);
    res.expect("plan succeeds");
    assert_eq!(launches(&out), vec![("a".into(), 1)]);
}

#[test]
fn clap_defaults_are_the_hard_ttl_and_ten_minutes() {
    let PoolCmd::Plan {
        max_age_secs,
        idle_retire_secs,
        ..
    } = parse_pool(&[
        "--max-seats",
        "1",
        "--max-seats-per-labels",
        "1",
        "--max-launch-per-tick",
        "1",
    ]);
    assert_eq!(max_age_secs, crate::core::pool_reconcile::HARD_TTL_SECS);
    assert_eq!(idle_retire_secs, 600);
}

#[test]
fn idle_retire_flag_changes_the_retire_threshold() {
    let seat = r#"{"queue":[],"seats":[{"id":"s1","labels":"l","state":"idle","age_secs":10,"idle_secs":300}]}"#;
    let base = [
        "--max-seats",
        "1",
        "--max-seats-per-labels",
        "1",
        "--max-launch-per-tick",
        "1",
    ];
    let (_, kept) = dispatch(&base, seat); // default 600 s: 300 s idle is kept
    assert!(kept.contains("\"nothing\""), "{kept}");
    let mut short = base.to_vec();
    short.extend(["--idle-retire-secs", "200"]);
    let (_, retired) = dispatch(&short, seat);
    assert!(retired.contains("\"retire\""), "{retired}");
}

#[test]
fn max_age_above_the_hard_ttl_is_clamped_through_the_cli() {
    let seat = r#"{"queue":[],"seats":[{"id":"s1","labels":"l","state":"idle","age_secs":43300,"idle_secs":0}]}"#;
    let flags = [
        "--max-seats",
        "1",
        "--max-seats-per-labels",
        "1",
        "--max-launch-per-tick",
        "1",
        "--max-age-secs",
        "999999",
    ];
    let (res, out) = dispatch(&flags, seat);
    res.expect("plan succeeds");
    assert!(
        out.contains("\"retire\""),
        "12 h + 100 s old seat must retire: {out}"
    );
}

#[test]
fn busy_seat_past_max_age_plans_drain() {
    let seat = r#"{"queue":[],"seats":[{"id":"s1","labels":"l","state":"busy","age_secs":50000,"idle_secs":0}]}"#;
    let (res, out) = run(&CAPS, seat);
    res.expect("plan succeeds");
    let v: serde_json::Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v[0]["action"], "drain");
    assert_eq!(v[0]["seat"], "s1");
}

#[test]
fn unknown_key_inside_a_seat_is_rejected_by_name() {
    let input = r#"{"queue":[],"seats":[{"id":"s1","labels":"l","state":"idle","age_secs":1,"idle_secs":0,"seat_extra":1}]}"#;
    let err = run(&CAPS, input).0.expect_err("unknown seat key must fail");
    assert_eq!(err.class(), ErrorClass::Validation);
    assert!(err.to_string().contains("seat_extra"), "{err}");
}

#[test]
fn unknown_key_inside_a_queue_entry_is_rejected_by_name() {
    let input =
        r#"{"queue":[{"labels":"l","queued":1,"oldest_age_secs":1,"queue_extra":1}],"seats":[]}"#;
    let err = run(&CAPS, input)
        .0
        .expect_err("unknown queue key must fail");
    assert_eq!(err.class(), ErrorClass::Validation);
    assert!(err.to_string().contains("queue_extra"), "{err}");
}

struct FailingReader;
impl std::io::Read for FailingReader {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("stdin closed"))
    }
}
struct FailingWriter;
impl std::io::Write for FailingWriter {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("stdout closed"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn stdin_read_failure_is_reported_not_panicked() {
    let err = run_plan(&CAPS, &mut FailingReader, &mut Vec::new()).expect_err("read fails");
    assert!(
        err.to_string()
            .contains("failed to read Snapshot from stdin"),
        "{err}"
    );
}

#[test]
fn stdout_write_failure_is_reported_not_panicked() {
    let mut r = Cursor::new(br#"{"queue":[],"seats":[]}"#.to_vec());
    let err = run_plan(&CAPS, &mut r, &mut FailingWriter).expect_err("write fails");
    assert!(
        err.to_string().contains("failed to write pool plan"),
        "{err}"
    );
}

/// Two busy seats of another label set use up 2 of `max_seats`; three label sets
/// each have 10 queued jobs. With (max_seats, per_labels, per_tick) = (7, 3, 4) the
/// plan is a=3, b=1. Every other assignment of those three numbers to the three
/// fields gives a different plan, so a swap of ANY two flags is caught.
const SHARED_POOL: &str = r#"{"queue":[
  {"labels":"a","queued":10,"oldest_age_secs":400},
  {"labels":"b","queued":10,"oldest_age_secs":400},
  {"labels":"c","queued":10,"oldest_age_secs":400}],
 "seats":[
  {"id":"z1","labels":"z","state":"busy","age_secs":1,"idle_secs":0},
  {"id":"z2","labels":"z","state":"busy","age_secs":1,"idle_secs":0}]}"#;

fn plan_for(max_seats: &str, per_labels: &str, per_tick: &str) -> Vec<(String, u64)> {
    let flags = [
        "--max-seats",
        max_seats,
        "--max-seats-per-labels",
        per_labels,
        "--max-launch-per-tick",
        per_tick,
    ];
    let (res, out) = dispatch(&flags, SHARED_POOL);
    res.expect("plan succeeds");
    launches(&out)
}

#[test]
fn any_swap_of_the_three_cap_flags_changes_the_plan() {
    let want: Vec<(String, u64)> = vec![("a".into(), 3), ("b".into(), 1)];
    assert_eq!(plan_for("7", "3", "4"), want);
    // The five other assignments of {7, 3, 4} to (max_seats, per_labels, per_tick).
    for (m, p, t) in [
        ("7", "4", "3"),
        ("3", "7", "4"),
        ("3", "4", "7"),
        ("4", "3", "7"),
        ("4", "7", "3"),
    ] {
        assert_ne!(plan_for(m, p, t), want, "({m},{p},{t}) must differ");
    }
}

// --- production wiring on real stdin: dispatch_pool and both Commands::Pool arms ---
//
// `dispatch_pool` reads the process stdin, so these run the test binary itself as a
// child with piped stdin (a bare in-process call would block on a terminal).

use super::dispatch::{dispatch as dispatch_string, dispatch_classified};

/// Does the work only when the parent set `FORJAR_POOL_CHILD`; otherwise a no-op.
#[test]
fn child_dispatch_via_real_stdin() {
    let Ok(mode) = std::env::var("FORJAR_POOL_CHILD") else {
        return;
    };
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let cmd = Commands::Pool(PoolCmd::Plan {
                max_seats: 1,
                max_seats_per_labels: 1,
                max_launch_per_tick: 1,
                max_age_secs: crate::core::pool_reconcile::HARD_TTL_SECS,
                idle_retire_secs: 600,
            });
            if mode == "classified" {
                let r = dispatch_classified(cmd, 0, false);
                println!("CLASS:{:?}", r.err().map(|e| e.class()));
            } else {
                println!("STRING:{:?}", dispatch_string(cmd, 0, false));
            }
        })
        .expect("spawn")
        .join()
        .expect("join");
}

fn run_child(mode: &str, stdin: &str) -> String {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe().expect("current_exe");
    let mut child = Command::new(exe)
        .args([
            "--exact",
            "cli::tests_pool::child_dispatch_via_real_stdin",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("FORJAR_POOL_CHILD", mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn child");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    let out = child.wait_with_output().expect("child output");
    String::from_utf8(out.stdout).expect("utf8")
}

const EMPTY: &str = r#"{"queue":[],"seats":[]}"#;

#[test]
fn classified_route_reads_stdin_and_prints_the_plan() {
    let out = run_child("classified", EMPTY);
    assert!(out.contains("\"action\": \"nothing\""), "{out}");
    assert!(out.contains("CLASS:None"), "{out}");
}

#[test]
fn classified_route_keeps_the_validation_class() {
    let out = run_child("classified", "not json");
    assert!(out.contains("CLASS:Some(Validation)"), "{out}");
}

#[test]
fn string_route_prints_the_plan_and_returns_ok() {
    let out = run_child("string", EMPTY);
    assert!(out.contains("\"action\": \"nothing\""), "{out}");
    assert!(out.contains("STRING:Ok(())"), "{out}");
}

#[test]
fn string_route_returns_the_error_message() {
    let out = run_child("string", "not json");
    assert!(
        out.contains("STRING:Err(\"failed to parse Snapshot JSON"),
        "{out}"
    );
}
