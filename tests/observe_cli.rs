//! `forjar observe` as a shipped binary: JSON lines on stdout.

use std::process::{Command, Output};

fn observe(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_forjar"))
        .arg("observe")
        .args(args)
        .output()
        .expect("run forjar")
}

#[test]
fn observe_prints_nine_json_lines_with_one_ts() {
    let out = observe(&["--host", "host-a"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<serde_json::Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).expect("each line is a JSON object"))
        .collect();
    assert_eq!(lines.len(), 9);
    let fields = [
        "host",
        "signal",
        "entity",
        "value_num",
        "value_text",
        "unit",
        "ts",
        "src",
        "status",
    ];
    let ts = lines[0]["ts"].clone();
    for v in &lines {
        let obj = v.as_object().expect("a JSON object");
        assert_eq!(obj.len(), fields.len(), "{v}");
        for f in fields {
            assert!(obj.contains_key(f), "{v} lacks {f}");
        }
        assert_eq!(v["host"], "host-a");
        assert_eq!(v["src"], "host-a");
        assert_eq!(v["ts"], ts);
        let ok = v["status"] == "ok";
        assert!(
            ok || (v["value_num"].is_null() && v["value_text"].is_null()),
            "{v}"
        );
    }
    // Every Linux host has a readable /proc/meminfo, so this row must be real.
    if cfg!(target_os = "linux") {
        let mem = lines.iter().find(|v| v["signal"] == "host.mem_total");
        let bytes = mem.and_then(|v| v["value_num"].as_f64());
        assert!(bytes.is_some_and(|b| b > 0.0), "{mem:?}");
    }
}

#[test]
fn observe_with_a_blank_host_exits_non_zero() {
    let out = observe(&["--host", "  "]);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
}
