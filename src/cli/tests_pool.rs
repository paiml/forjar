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

// ---- #894: `forjar pool reconcile` (one decide() per tick over a snapshot) ----

use super::pool::run_reconcile;

fn reconcile_one(max_hosts: u32, json: &str) -> Result<String, crate::core::error::ForjarError> {
    let mut out = Vec::new();
    run_reconcile(max_hosts, json.as_bytes(), &mut out)?;
    Ok(String::from_utf8(out).unwrap())
}

const IDLE_POOL: &str = r#"{"hosts":1,"idle_seats":1,"busy_seats":0,"queued_eligible":0,"oldest_queued_secs":null,"quiet_secs":0,"oldest_host_age_secs":60}"#;

#[test]
fn reconcile_holds_when_nothing_is_due() {
    assert_eq!(
        reconcile_one(2, IDLE_POOL).unwrap(),
        "{\"action\":\"hold\"}\n"
    );
}

#[test]
fn reconcile_scales_up_on_an_aged_queued_job() {
    let json = r#"{"hosts":0,"idle_seats":0,"busy_seats":0,"queued_eligible":1,"oldest_queued_secs":301,"quiet_secs":0,"oldest_host_age_secs":0}"#;
    assert_eq!(
        reconcile_one(2, json).unwrap(),
        "{\"action\":\"scale_up\"}\n"
    );
}

#[test]
fn reconcile_scales_to_zero_after_ten_quiet_minutes() {
    let json = r#"{"hosts":1,"idle_seats":1,"busy_seats":0,"queued_eligible":0,"oldest_queued_secs":null,"quiet_secs":600,"oldest_host_age_secs":60}"#;
    assert_eq!(
        reconcile_one(2, json).unwrap(),
        "{\"action\":\"scale_to_zero\"}\n"
    );
}

#[test]
fn reconcile_at_max_hosts_holds_instead_of_scaling_up() {
    let json = r#"{"hosts":2,"idle_seats":0,"busy_seats":2,"queued_eligible":9,"oldest_queued_secs":999,"quiet_secs":0,"oldest_host_age_secs":60}"#;
    assert_eq!(reconcile_one(2, json).unwrap(), "{\"action\":\"hold\"}\n");
}

#[test]
fn reconcile_malformed_snapshot_is_validation() {
    let e = reconcile_one(2, "{not json").unwrap_err();
    assert_eq!(e.class(), ErrorClass::Validation);
}

#[test]
fn reconcile_failing_reader_returns_a_named_error() {
    let e = run_reconcile(2, BadReader, Vec::new()).unwrap_err();
    assert!(
        e.message().contains("cannot read snapshot") && e.message().contains("disk gone"),
        "{e}"
    );
}

#[test]
fn reconcile_failing_writer_returns_a_named_error() {
    let e = run_reconcile(2, IDLE_POOL.as_bytes(), BadWriter).unwrap_err();
    assert!(
        e.message().contains("cannot write") && e.message().contains("pipe shut"),
        "{e}"
    );
}

#[test]
fn pool_reconcile_parses_max_hosts() {
    let cmd = std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            <PoolCli as clap::Parser>::try_parse_from([
                "forjar",
                "pool",
                "reconcile",
                "--max-hosts",
                "7",
            ])
            .expect("clap parse")
            .cmd
        })
        .unwrap()
        .join()
        .unwrap();
    match cmd {
        Commands::Pool(PoolCmd::Reconcile(a)) => assert_eq!(a.max_hosts, 7),
        other => panic!("not pool reconcile: {other:?}"),
    }
}

// ---- #1906: flag mapping, clamp and idle flag through the reader/writer entry ----

/// Plan `json` under the caps parsed from `flags` (the real clap path) and return the printed actions.
fn plan_with(flags: &[&str], json: &str) -> Vec<serde_json::Value> {
    let caps = caps_of(flags);
    let mut out = Vec::new();
    run_plan(&caps, json.as_bytes(), &mut out).unwrap();
    lines(&String::from_utf8(out).unwrap())
}

fn three_caps(ms: u32, pl: u32, lt: u32) -> Vec<String> {
    [
        "--max-seats",
        &ms.to_string(),
        "--max-seats-per-labels",
        &pl.to_string(),
        "--max-launch-per-tick",
        &lt.to_string(),
    ]
    .map(String::from)
    .to_vec()
}

/// `other` busy seats of another label set and `same` busy seats of label `l`, plus a deep queue for `l`.
fn pool_json(other: u32, same: u32) -> String {
    let seat = |i: String, l: &str| {
        format!(r#"{{"id":"{i}","labels":"{l}","state":"busy","age_secs":1,"idle_secs":0}}"#)
    };
    let seats: Vec<String> = (0..other)
        .map(|i| seat(format!("o{i}"), "o"))
        .chain((0..same).map(|i| seat(format!("s{i}"), "l")))
        .collect();
    format!(
        r#"{{"queue":[{{"labels":"l","queued":100,"oldest_age_secs":0}}],"seats":[{}]}}"#,
        seats.join(",")
    )
}

/// Launch count printed for one scenario (0 when no launch line is printed).
fn launched(flags: &[String], other: u32, same: u32) -> u64 {
    let f: Vec<&str> = flags.iter().map(String::as_str).collect();
    plan_with(&f, &pool_json(other, same))
        .iter()
        .filter(|v| v["action"] == "launch")
        .map(|v| v["count"].as_u64().unwrap())
        .sum()
}

#[test]
fn all_six_assignments_of_the_three_caps_print_the_documented_launch_counts() {
    let perms = [
        (5, 6, 7),
        (5, 7, 6),
        (6, 5, 7),
        (6, 7, 5),
        (7, 5, 6),
        (7, 6, 5),
    ];
    let scenarios: Vec<(u32, u32)> = [0, 1, 3, 5]
        .iter()
        .flat_map(|&o| [0, 1, 3, 5].map(|s| (o, s)))
        .collect();
    for (ms, pl, lt) in perms {
        let flags = three_caps(ms, pl, lt);
        let got: Vec<u64> = scenarios
            .iter()
            .map(|&(o, s)| launched(&flags, o, s))
            .collect();
        // Documented semantics: min(queued, label room, pool room, per-tick budget).
        let want: Vec<u64> = scenarios
            .iter()
            .map(|&(o, s)| {
                let label_room = pl.saturating_sub(s);
                let pool_room = ms.saturating_sub(o + s);
                100.min(label_room).min(pool_room).min(lt) as u64
            })
            .collect();
        assert_eq!(got, want, "caps ({ms},{pl},{lt})");
    }
}

#[test]
fn max_age_above_the_hard_ttl_is_clamped_through_the_cli() {
    let base = [
        "--max-seats",
        "9",
        "--max-seats-per-labels",
        "9",
        "--max-launch-per-tick",
        "9",
    ];
    let huge = (HARD_TTL_SECS * 4).to_string();
    let flags: Vec<&str> = base
        .iter()
        .copied()
        .chain(["--max-age-secs", huge.as_str()])
        .collect();
    let seat = |age: u64| {
        format!(
            r#"{{"queue":[],"seats":[{{"id":"b","labels":"l","state":"busy","age_secs":{age},"idle_secs":0}}]}}"#
        )
    };
    let v = plan_with(&flags, &seat(HARD_TTL_SECS));
    assert_eq!(
        (v.len(), v[0]["action"].as_str()),
        (1, Some("drain")),
        "{v:?}"
    );
    assert!(plan_with(&flags, &seat(HARD_TTL_SECS - 1)).is_empty());
}

#[test]
fn lower_idle_retire_value_retires_a_seat_the_default_keeps() {
    let base = [
        "--max-seats",
        "9",
        "--max-seats-per-labels",
        "9",
        "--max-launch-per-tick",
        "9",
    ];
    let json = r#"{"queue":[],"seats":[{"id":"i","labels":"l","state":"idle","age_secs":10,"idle_secs":300}]}"#;
    assert!(
        plan_with(&base, json).is_empty(),
        "default 600 keeps a 300 s idle seat"
    );
    let flags: Vec<&str> = base
        .iter()
        .copied()
        .chain(["--idle-retire-secs", "100"])
        .collect();
    let v = plan_with(&flags, json);
    assert_eq!(
        (v.len(), v[0]["action"].as_str(), v[0]["seat"].as_str()),
        (1, Some("retire"), Some("i"))
    );
}
