use super::*;
use std::fs;
use std::path::Path;

const ROWS: usize = 9;

/// The signals that read /proc. `host.cpus` reads the process, not /proc.
const PROC_SIGNALS: [&str; 8] = [
    "host.load1",
    "host.load5",
    "host.tasks",
    "host.mem_avail",
    "host.mem_total",
    "host.swap_used",
    "host.uptime",
    "host.boot_id",
];

fn full_proc(dir: &Path) {
    fs::create_dir_all(dir.join("sys/kernel/random")).unwrap();
    fs::write(dir.join("loadavg"), "0.52 0.45 0.31 1/234 5678\n").unwrap();
    fs::write(
        dir.join("meminfo"),
        "MemTotal:       16384000 kB\nMemFree:         2000000 kB\n\
         MemAvailable:    8192000 kB\nSwapTotal:       2048000 kB\nSwapFree:        1024000 kB\n",
    )
    .unwrap();
    fs::write(dir.join("uptime"), "12345.67 2345.67\n").unwrap();
    fs::write(dir.join("sys/kernel/random/boot_id"), "abc-123\n").unwrap();
}

fn find<'a>(rows: &'a [Sample], signal: &str) -> &'a Sample {
    rows.iter()
        .find(|r| r.signal == signal)
        .expect("every signal has a row")
}

#[test]
fn full_proc_gives_exact_values_and_units() {
    let dir = tempfile::tempdir().unwrap();
    full_proc(dir.path());
    let rows = collect(dir.path(), true);
    assert_eq!(rows.len(), ROWS);
    let num = |s: &str| find(&rows, s).value_num;
    assert_eq!(num("host.load1"), Some(0.52));
    assert_eq!(num("host.load5"), Some(0.45));
    assert_eq!(num("host.tasks"), Some(234.0));
    assert_eq!(num("host.mem_avail"), Some(8192000.0 * 1024.0));
    assert_eq!(num("host.mem_total"), Some(16384000.0 * 1024.0));
    assert_eq!(num("host.swap_used"), Some(1024000.0 * 1024.0));
    assert_eq!(num("host.uptime"), Some(12345.67));
    assert_eq!(
        find(&rows, "host.boot_id").value_text.as_deref(),
        Some("abc-123")
    );
    let units = [
        ("host.load1", "load"),
        ("host.load5", "load"),
        ("host.tasks", "count"),
        ("host.mem_avail", "bytes"),
        ("host.mem_total", "bytes"),
        ("host.swap_used", "bytes"),
        ("host.uptime", "seconds"),
        ("host.boot_id", ""),
        ("host.cpus", "count"),
    ];
    for (signal, unit) in units {
        assert_eq!(find(&rows, signal).unit, unit, "{signal}");
    }
    let cpus = find(&rows, "host.cpus");
    assert_eq!(cpus.status, Status::Ok);
    assert!(cpus.value_num.is_some_and(|n| n >= 1.0));
}

#[test]
fn empty_proc_marks_each_proc_signal_not_measured_and_never_zero() {
    let dir = tempfile::tempdir().unwrap();
    let rows = collect(dir.path(), true);
    assert_eq!(rows.len(), ROWS);
    for signal in PROC_SIGNALS {
        let r = find(&rows, signal);
        assert_eq!(r.status, Status::NotMeasured, "{signal}");
        assert!(r.value_num.is_none() && r.value_text.is_none(), "{signal}");
        assert!(!r.reason.is_empty(), "{signal} has no reason");
    }
    assert!(rows.iter().all(|r| r.value_num != Some(0.0)));
}

#[test]
fn a_bad_loadavg_field_leaves_the_other_loadavg_signals_alone() {
    let dir = tempfile::tempdir().unwrap();
    full_proc(dir.path());
    fs::write(dir.path().join("loadavg"), "0.50 words 0.30 2/345 678\n").unwrap();
    let rows = collect(dir.path(), true);
    let load1 = find(&rows, "host.load1");
    assert_eq!((load1.status, load1.value_num), (Status::Ok, Some(0.5)));
    let tasks = find(&rows, "host.tasks");
    assert_eq!((tasks.status, tasks.value_num), (Status::Ok, Some(345.0)));
    let load5 = find(&rows, "host.load5");
    assert_eq!(load5.status, Status::NotMeasured);
    assert!(load5.value_num.is_none() && !load5.reason.is_empty());
}

#[test]
fn broken_content_is_not_measured_and_the_row_count_holds() {
    // (file, broken content, the signals that file feeds)
    let cases: &[(&str, &str, &[&str])] = &[
        ("loadavg", "x y z 1/2\n", &["host.load1", "host.load5"]),
        ("loadavg", "0.1 0.2 0.3\n", &["host.tasks"]),
        ("loadavg", "nan 0.2 0.3 1/2\n", &["host.load1"]),
        ("loadavg", "0.1 inf 0.3 1/2\n", &["host.load5"]),
        (
            "meminfo",
            "MemTotal: x kB\nMemAvailable: 1 kB\nSwapTotal: 1 kB\nSwapFree: 0 kB\n",
            &["host.mem_total"],
        ),
        (
            "meminfo",
            "MemTotal: 1 kB\nMemAvailable: nan kB\nSwapTotal: 1 kB\nSwapFree: 0 kB\n",
            &["host.mem_avail"],
        ),
        (
            "meminfo",
            "MemTotal: 1 kB\nMemAvailable: 1 kB\nSwapTotal: inf kB\nSwapFree: 0 kB\n",
            &["host.swap_used"],
        ),
        (
            "meminfo",
            "MemTotal: 1 kB\nMemAvailable: 1 kB\nSwapTotal: 1 kB\n",
            &["host.swap_used"],
        ),
        (
            "meminfo",
            "MemTotal: 1e306 kB\nMemAvailable: 1 kB\nSwapTotal: 1e306 kB\nSwapFree: 0 kB\n",
            &["host.mem_total", "host.swap_used"],
        ),
        ("uptime", "nan 1\n", &["host.uptime"]),
        ("uptime", "inf\n", &["host.uptime"]),
        ("uptime", "", &["host.uptime"]),
        ("uptime", "-1 1\n", &["host.uptime"]),
        (
            "meminfo",
            "MemTotal: 1 kB\nMemAvailable: 1 kB\nSwapTotal: 1 kB\nSwapFree: 2 kB\n",
            &["host.swap_used"],
        ),
        ("sys/kernel/random/boot_id", "  \n", &["host.boot_id"]),
    ];
    for (file, content, signals) in cases {
        let dir = tempfile::tempdir().unwrap();
        full_proc(dir.path());
        fs::write(dir.path().join(file), content).unwrap();
        let rows = collect(dir.path(), true);
        assert_eq!(rows.len(), ROWS, "{file}: {content:?}");
        for signal in *signals {
            let r = find(&rows, signal);
            assert_eq!(
                r.status,
                Status::NotMeasured,
                "{file}: {content:?} -> {signal}"
            );
            assert!(r.value_num.is_none() && r.value_text.is_none(), "{signal}");
            assert!(!r.reason.is_empty(), "{signal}");
        }
    }
}

#[test]
fn off_linux_proc_signals_are_not_applicable_and_no_file_is_read() {
    let dir = tempfile::tempdir().unwrap();
    full_proc(dir.path());
    let rows = collect(dir.path(), false);
    assert_eq!(rows.len(), ROWS);
    for signal in PROC_SIGNALS {
        assert_eq!(
            find(&rows, signal).status,
            Status::NotApplicable,
            "{signal}"
        );
    }
    assert_eq!(find(&rows, "host.cpus").status, Status::Ok);
}
