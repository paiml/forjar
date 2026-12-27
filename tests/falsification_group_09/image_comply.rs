//! `forjar image comply` asks the program itself for its version (#1556).
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Exit code and output. `tool` prints 1.2.3; DIR in the config is its directory.
fn comply(resources: &str, args: &[&str]) -> (Option<i32>, String) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    script(&bin.join("tool"), "echo 'tool 1.2.3'");
    // Its record names another version than the program: the program is right.
    let list = "[ \"$1\" = install ] && printf 'tool v9.9.9:\\n    tool\\n'";
    script(&bin.join("cargo"), list);
    let config = format!(
        "version: \"1.0\"\nname: fx\nparams: {{want: \"1.2.3\", newest: latest}}\nmachines:\n  \
         m1: {{hostname: a, addr: 127.0.0.1}}\n  m2: {{hostname: b, addr: 10.0.0.2}}\n\
         resources:{}\n",
        resources.replace("DIR", bin.to_str().unwrap())
    );
    std::fs::write(dir.path().join("forjar.yaml"), config).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_forjar"));
    cmd.args(["image", "comply"])
        .args(args)
        .current_dir(dir.path());
    cmd.env("PATH", path).env("CARGO_HOME", dir.path());
    let out = cmd.stdin(Stdio::null()).output().unwrap();
    let text = [out.stdout, out.stderr].concat();
    (out.status.code(), String::from_utf8(text).unwrap())
}

fn release(id: &str, machine: &str, tag: &str) -> String {
    format!(
        "\n  {id}: {{type: github_release, machine: {machine}, repo: o/tool, tag: \"{tag}\", \
         asset_pattern: \"*x*\", binary: tool, install_dir: DIR}}"
    )
}

fn package(provider: &str, version: &str) -> String {
    format!(
        "\n  p: {{type: package, machine: m1, provider: {provider}, packages: [tool], \
         version: \"{version}\"}}"
    )
}

#[test]
fn the_version_that_the_program_prints_decides() {
    let absent = release("a", "m1", "v1.2.3").replace("tag:", "state: absent, tag:");
    for (resources, want) in [
        (release("a", "m1", "v1.2.3"), 0),
        (release("a", "m1", "v{{params.want}}"), 0),
        (release("a", "m1", "v1.2.4"), 1),
        (
            release("a", "m1", "v1.2.3").replace("binary: tool", "binary: gone"),
            1,
        ),
        (package("cargo", "1.2.3"), 0),
        (package("cargo", "9.9.9"), 1),
        // Not asked of the program, or nothing to ask: never a pass.
        (package("uv", "1.2.3"), 2),
        (release("a", "m1", "nightly"), 2),
        (release("a", "m1", "latest"), 2),
        (" {}".to_string(), 2),
        // From the review of #2513: what comes from params counts as well.
        (release("a", "m1", "{{params.newest}}"), 2),
        (package("cargo", "{{params.newest}}"), 2),
        (package("cargo", "{{params.want}}"), 0),
        (absent, 2),
    ] {
        let (code, out) = comply(&resources, &[]);
        assert_eq!(code, Some(want), "{resources}: {out}");
        let (_, out) = comply(&resources, &["--format", "json"]);
        let doc = out
            .rsplit_once('}')
            .map(|(doc, _)| format!("{doc}}}"))
            .unwrap();
        serde_json::from_str::<serde_json::Value>(&doc).expect(&out);
    }
    let (_, out) = comply(&release("a", "m1", "v1.2.4"), &[]);
    assert!(
        out.contains("pinned: v1.2.4") && out.contains("1.2.3"),
        "{out}"
    );
}

#[test]
fn only_the_pins_of_this_computer_count_and_image_itself_still_works() {
    let two = release("a", "m1", "v1.2.3") + &release("b", "m2", "v9.9.9");
    assert_eq!(comply(&two, &[]).0, Some(2));
    assert_eq!(comply(&two, &["-m", "m1"]).0, Some(0));
    assert_eq!(comply(&two, &["-m", "m2"]).0, Some(1));
    let mut help = Command::new(env!("CARGO_BIN_EXE_forjar"));
    let help = help.args(["image", "--help"]).output().unwrap();
    assert!(String::from_utf8_lossy(&help.stdout).contains("--user-data"));
}
