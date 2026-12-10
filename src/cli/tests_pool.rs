//! Tests for the pool plan handler (#1904).

use super::pool::run_plan;
use crate::core::error::ErrorClass;
use crate::core::pool_plan::Caps;
use std::io::{Error, ErrorKind, Read, Write};

const CAPS: Caps = Caps {
    max_seats: 10,
    max_seats_per_labels: 5,
    max_launch_per_tick: 3,
    max_age_secs: 3600,
    idle_retire_secs: 300,
};

fn run(json: &str) -> (Result<(), crate::core::error::ForjarError>, String) {
    let mut out = Vec::new();
    let r = run_plan(&CAPS, json.as_bytes(), &mut out);
    (r, String::from_utf8(out).unwrap())
}

fn lines(out: &str) -> Vec<serde_json::Value> {
    out.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn queued_job_without_a_seat_prints_one_launch_with_normalized_labels() {
    let (r, out) =
        run(r#"{"queue":[{"labels":" Linux, X64 ","queued":1,"oldest_age_secs":0}],"seats":[]}"#);
    r.unwrap();
    let v = lines(&out);
    assert_eq!(v.len(), 1, "{out}");
    assert_eq!(v[0]["action"], "launch");
    assert_eq!(v[0]["labels"], "linux,x64");
    assert_eq!(v[0]["count"], 1);
}

#[test]
fn idle_seat_past_the_idle_limit_prints_retire() {
    let (r, out) = run(
        r#"{"queue":[],"seats":[{"id":"s1","labels":"l","state":"idle","age_secs":10,"idle_secs":300}]}"#,
    );
    r.unwrap();
    let v = lines(&out);
    assert_eq!(
        (v.len(), v[0]["action"].as_str(), v[0]["seat"].as_str()),
        (1, Some("retire"), Some("s1"))
    );
}

#[test]
fn busy_seat_past_max_age_prints_drain() {
    let (r, out) = run(
        r#"{"queue":[],"seats":[{"id":"s2","labels":"l","state":"busy","age_secs":3600,"idle_secs":0}]}"#,
    );
    r.unwrap();
    let v = lines(&out);
    assert_eq!((v.len(), v[0]["action"].as_str()), (1, Some("drain")));
}

#[test]
fn empty_snapshot_prints_nothing() {
    let (r, out) = run(r#"{"queue":[],"seats":[]}"#);
    r.unwrap();
    assert_eq!(out, "");
}

#[test]
fn malformed_json_is_validation_and_prints_nothing() {
    let (r, out) = run("{not json");
    assert_eq!(r.unwrap_err().class(), ErrorClass::Validation);
    assert_eq!(out, "");
}

#[test]
fn duplicate_seat_id_is_validation_and_prints_nothing() {
    let seat = r#"{"id":"s","labels":"l","state":"idle","age_secs":1,"idle_secs":1}"#;
    let (r, out) = run(&format!(r#"{{"queue":[],"seats":[{seat},{seat}]}}"#));
    let e = r.unwrap_err();
    assert_eq!(e.class(), ErrorClass::Validation);
    assert!(e.message().contains("duplicate seat id"), "{e}");
    assert_eq!(out, "");
}

struct BadReader;
impl Read for BadReader {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(Error::other("disk gone"))
    }
}

struct BadWriter;
impl Write for BadWriter {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(Error::new(ErrorKind::BrokenPipe, "pipe shut"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn failing_reader_returns_a_named_error() {
    let e = run_plan(&CAPS, BadReader, Vec::new()).unwrap_err();
    assert!(
        e.message().contains("cannot read snapshot") && e.message().contains("disk gone"),
        "{e}"
    );
}

#[test]
fn failing_writer_returns_a_named_error() {
    let json = r#"{"queue":[{"labels":"l","queued":1,"oldest_age_secs":0}],"seats":[]}"#;
    let e = run_plan(&CAPS, json.as_bytes(), BadWriter).unwrap_err();
    assert!(
        e.message().contains("cannot write plan") && e.message().contains("pipe shut"),
        "{e}"
    );
}

// ---- #1905: CLI args, caps mapping, dispatch routing ----

use super::commands::{Commands, PoolCmd};
use crate::core::pool_reconcile::HARD_TTL_SECS;

#[derive(clap::Parser, Debug)]
struct PoolCli {
    #[command(subcommand)]
    cmd: Commands,
}

fn pool_cmd(extra: &[&str]) -> Commands {
    let mut argv: Vec<String> = ["forjar", "pool", "plan"].map(String::from).to_vec();
    argv.extend(extra.iter().map(|s| s.to_string()));
    // Clap parsing of the full command tree overflows the default 2 MiB test stack.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            <PoolCli as clap::Parser>::try_parse_from(argv)
                .expect("clap parse")
                .cmd
        })
        .unwrap()
        .join()
        .unwrap()
}

fn caps_of(extra: &[&str]) -> Caps {
    match pool_cmd(extra) {
        Commands::Pool(PoolCmd::Plan(a)) => a.caps(),
        other => panic!("not pool plan: {other:?}"),
    }
}

#[test]
fn defaults_are_the_hard_ttl_and_600_idle() {
    let c = caps_of(&[
        "--max-seats",
        "1",
        "--max-seats-per-labels",
        "1",
        "--max-launch-per-tick",
        "1",
    ]);
    assert_eq!(c.max_age_secs, HARD_TTL_SECS);
    assert_eq!(c.idle_retire_secs, 600);
}

#[test]
fn each_flag_lands_in_its_own_field() {
    let c = caps_of(&[
        "--max-seats",
        "11",
        "--max-seats-per-labels",
        "22",
        "--max-launch-per-tick",
        "33",
        "--max-age-secs",
        "44",
        "--idle-retire-secs",
        "55",
    ]);
    assert_eq!(
        (
            c.max_seats,
            c.max_seats_per_labels,
            c.max_launch_per_tick,
            c.max_age_secs,
            c.idle_retire_secs
        ),
        (11, 22, 33, 44, 55)
    );
}
