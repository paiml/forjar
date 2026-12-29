//! PMAT-2521: a `validate --check-*` that ran twice printed its findings in two
//! orders, so two outputs could not be compared.

use std::process::Command;

const CONFIG: &str = r#"
version: "1.0"
name: order
params: {alpha: a, beta: b, gamma: g, delta: d, epsilon: e}
machines:
  m1: {hostname: m1, addr: 10.0.0.1}
  m2: {hostname: m2, addr: 10.0.0.2}
  m3: {hostname: m3, addr: 10.0.0.3}
resources:
  a: {type: file, machine: m1, path: /etc/a, content: "x {{params.none}}", owner: root, mode: "0777", tags: [web, db]}
  b: {type: file, machine: m2, path: /etc/a, content: y, group: web, depends_on: [a], tags: [db]}
  c: {type: file, machine: [m1, m2, m3], path: /etc/c, source: /nowhere, owner: app, depends_on: [a, b], tags: [cache, web]}
  d: {type: service, machine: m1, name: nginx, depends_on: [c], resource_group: g1}
  e: {type: package, machine: m3, provider: apt, packages: [curl, git], depends_on: [a], resource_group: g2}
  f: {type: service, machine: m2, name: redis}
  g: {type: package, machine: m2, provider: cargo, packages: [ripgrep], depends_on: [d, e]}
"#;

fn forjar(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_forjar"))
        .args(args)
        .output()
        .expect("forjar runs");
    format!(
        "{:?}\n{}\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Every `--check-*` flag of `validate`, with whether it takes a value.
fn flags() -> Vec<(String, bool)> {
    let help = forjar(&["validate", "--help"]);
    let lines = help.lines().map(str::trim);
    lines
        .filter(|l| l.starts_with("--check-") || l.starts_with("--exhaustive"))
        .map(|l| {
            let word = l.split_whitespace().next().unwrap_or(l);
            (word.to_string(), l.contains('<'))
        })
        .collect()
}

#[test]
fn every_check_prints_the_same_twice() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = dir.path().join("forjar.yaml");
    std::fs::write(&file, CONFIG).expect("config");
    let file = file.to_str().expect("utf-8");
    let flags: Vec<_> = flags().into_iter().filter(|(_, value)| !value).collect();
    assert!(flags.len() > 100, "only {} checks found", flags.len());

    let differs = |flag: &str| {
        let run = || forjar(&["validate", "-f", file, flag]);
        let first = run();
        (0..5).any(|_| run() != first)
    };
    let threads = 8;
    let found: Vec<String> = std::thread::scope(|s| {
        let parts = flags.chunks(flags.len().div_ceil(threads));
        let work: Vec<_> = parts
            .map(|part| {
                s.spawn(move || {
                    let bad = part.iter().filter(|(f, _)| differs(f));
                    bad.map(|(f, _)| f.clone()).collect::<Vec<_>>()
                })
            })
            .collect();
        work.into_iter()
            .flat_map(|w| w.join().expect("a thread"))
            .collect()
    });
    assert!(found.is_empty(), "another order at another run: {found:?}");
}

/// The review of #2538 found this one: the config is refused before a check runs.
#[test]
fn a_cycle_is_named_the_same_twice() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = dir.path().join("forjar.yaml");
    let mut config =
        "version: \"1.0\"\nname: ring\nmachines: {m: {hostname: m, addr: 127.0.0.1}}\nresources:\n"
            .to_string();
    for i in 0..6 {
        let next = (i + 1) % 6;
        config += &format!(
            "  r{i}: {{type: file, machine: m, path: /tmp/r{i}, content: x, depends_on: [r{next}]}}\n"
        );
    }
    std::fs::write(&file, config).expect("config");
    for _ in 0..6 {
        let said = forjar(&["validate", "-f", file.to_str().expect("utf-8")]);
        assert!(said.contains("r0, r1, r2, r3, r4, r5"), "{said}");
    }
}

/// Found in review as well: which unknown param is named first.
#[test]
fn an_unknown_param_is_named_the_same_twice() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = dir.path().join("forjar.yaml");
    let config = r#"
version: "1.0"
name: backup
machines: {m: {hostname: m, addr: 127.0.0.1}}
resources:
  b:
    type: backup_sync
    machine: m
    backup_source: [/srv]
    backup_remote: "r:b"
    backup_remote_type: s3
    backup_remote_config: {a: "{{params.pa}}", b: "{{params.pb}}", c: "{{params.pc}}", d: "{{params.pd}}"}
"#;
    std::fs::write(&file, config).expect("config");
    for _ in 0..8 {
        let said = forjar(&["validate", "--strict", "-f", file.to_str().expect("utf-8")]);
        let first = said.contains("pa") && !["pb", "pc", "pd"].iter().any(|p| said.contains(p));
        assert!(first, "{said}");
    }
}

/// Found in review, round four: the warnings about an include.
#[test]
fn overwritten_params_are_named_in_order() {
    let dir = tempfile::tempdir().expect("a folder");
    let params = "params: {pa: 1, pb: 2, pc: 3, pd: 4, pe: 5}";
    let head = "version: \"1.0\"\nname: inc\n";
    let more = format!("{head}{params}\n");
    std::fs::write(dir.path().join("more.yaml"), more).expect("include");
    let file = dir.path().join("forjar.yaml");
    let config = format!("{head}includes: [more.yaml]\n{params}\nmachines: {{m: {{hostname: m, addr: 127.0.0.1}}}}\nresources: {{}}\n");
    std::fs::write(&file, config).expect("config");
    for _ in 0..6 {
        let said = forjar(&["validate", "-f", file.to_str().expect("utf-8")]);
        let at: Vec<_> = ["pa", "pb", "pc", "pd", "pe"]
            .map(|p| said.find(&format!("overwrites param '{p}'")))
            .to_vec();
        assert!(at[0].is_some() && at.is_sorted(), "{said}");
    }
}
