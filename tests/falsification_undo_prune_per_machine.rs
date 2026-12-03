//! forjar#1574 review: once `destroy` visits every machine of a multi-machine
//! resource, the destroy `undo` runs for "absent from the target generation"
//! must be narrowed per (resource, machine). Passing a resource with its full
//! machine list removed it, and the data under it, from machines where the
//! target generation still held it.
//!
//! The two machines are containers served by `tests/fake_runtime/docker`, so
//! each has its own bytes at the same managed path. The cases drive the real
//! binary and assert what is on each machine.

#![cfg(unix)]

use std::path::PathBuf;
use std::process::Command;

const FORJAR: &str = env!("CARGO_BIN_EXE_forjar");

struct Sbx {
    dir: PathBuf,
}

impl Sbx {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("forjar-1574-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for m in ["a", "b"] {
            std::fs::create_dir_all(dir.join("root").join(format!("fj-{m}"))).unwrap();
        }
        Self { dir }
    }
    /// One managed directory `d` on `machines`.
    fn write_config(&self, machines: &str) {
        let machine = |m: &str| {
            format!(
                "  {m}: {{ hostname: {m}, addr: container, transport: container, \
                 container: {{ runtime: docker, name: fj-{m}, ephemeral: false }} }}\n"
            )
        };
        let yaml = format!(
            "version: \"1.0\"\nname: undo\npolicy: {{ snapshot_generations: 10 }}\n\
             machines:\n{}{}resources:\n  \
             d: {{ type: file, state: directory, machine: {machines}, path: /fjroot/d }}\n",
            machine("a"),
            machine("b"),
        );
        std::fs::write(self.dir.join("forjar.yaml"), yaml).unwrap();
    }
    fn run(&self, args: &[&str]) -> String {
        let shim = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake_runtime");
        let path = format!("{shim}:{}", std::env::var("PATH").unwrap_or_default());
        let out = Command::new(FORJAR)
            .args(args)
            .arg("-f")
            .arg(self.dir.join("forjar.yaml"))
            .arg("--state-dir")
            .arg(self.dir.join("state"))
            .env("PATH", path)
            .env("FJ_ROOT", self.dir.join("root"))
            .current_dir(&self.dir)
            .output()
            .expect("run forjar");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "forjar {args:?} failed:\n{text}");
        text
    }
    fn managed(&self, machine: &str) -> PathBuf {
        self.dir.join("root").join(format!("fj-{machine}/d"))
    }
    /// Data forjar did not write, inside the managed directory on `machine`.
    fn put_data(&self, machine: &str) {
        std::fs::write(self.managed(machine).join("keep"), "precious").unwrap();
    }
    fn assert_data(&self, machine: &str, what: &str) {
        let got = std::fs::read_to_string(self.managed(machine).join("keep")).unwrap_or_default();
        assert_eq!(got, "precious", "{what}: data on {machine} was destroyed");
    }
}

impl Drop for Sbx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// apply [a,b] -> `destroy -m a` -> apply -> undo. The target generation holds
/// `d` on b, so undo removes it from a only.
#[test]
fn undo_onto_a_narrowed_destroy_leaves_the_other_machine_alone() {
    let sb = Sbx::new("narrowed");
    sb.write_config("[a, b]");
    sb.run(&["apply", "--yes"]);
    sb.put_data("b");
    sb.run(&["destroy", "-m", "a", "--yes"]);
    assert!(!sb.managed("a").exists(), "destroy -m a left d on a");
    sb.run(&["apply", "--yes"]);
    assert!(sb.managed("a").exists(), "apply did not restore d on a");
    let out = sb.run(&["undo", "--yes"]);
    sb.assert_data("b", &out);
    assert!(!sb.managed("a").exists(), "undo left d on a:\n{out}");
}

/// apply [b] -> data appears on b -> apply [a,b] -> undo. Adding a machine and
/// undoing it must not touch the machine that was there all along.
#[test]
fn undo_of_an_added_machine_leaves_the_original_machine_alone() {
    let sb = Sbx::new("added");
    sb.write_config("[b]");
    sb.run(&["apply", "--yes"]);
    sb.put_data("b");
    sb.write_config("[a, b]");
    sb.run(&["apply", "--yes"]);
    assert!(
        sb.managed("a").exists(),
        "second apply did not create d on a"
    );
    let out = sb.run(&["undo", "--yes"]);
    sb.assert_data("b", &out);
    assert!(!sb.managed("a").exists(), "undo left d on a:\n{out}");
}
