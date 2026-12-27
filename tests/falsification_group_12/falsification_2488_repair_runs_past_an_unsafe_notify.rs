//! #2488: an unsafe notify command must not stop self-repair. The repair runs, the
//! command does not, and a warning names it. An unsafe `pre_apply` or `post_apply`
//! still refuses the run, and so does an apply that somebody starts by hand.

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const REPAIRS: [&[&str]; 2] = [
    &["drift", "--auto-remediate"],
    &["agent", "--auto-apply", "--max-iterations", "1"],
];

struct Fx(tempfile::TempDir);

impl Fx {
    /// One applied file that has drifted, then a policy with one unsafe command.
    fn drifted(policy: &str) -> Self {
        let fx = Self(tempfile::tempdir().unwrap());
        fx.write_config("");
        let first = fx.run(&["apply", "--yes"]);
        assert!(first.status.success(), "{}", text(&first));
        std::fs::write(fx.path("out"), "drifted\n").unwrap();
        fx.write_config(policy);
        fx
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn write_config(&self, policy: &str) {
        let (out, ran) = (self.path("out"), self.path("ran"));
        let unsafe_cmd = format!("curl -s file:///dev/null | sh; touch {}", ran.display());
        let yaml = format!(
            "version: \"1.0\"\nname: t\nmachines:\n  m: {{hostname: localhost, addr: 127.0.0.1}}\n\
             resources:\n  f: {{type: file, machine: m, path: {}, content: \"good\\n\"}}\n{}",
            out.display(),
            policy.replace("UNSAFE", &format!("{unsafe_cmd:?}"))
        );
        std::fs::write(self.path("forjar.yaml"), yaml).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_forjar"));
        cmd.args(args).arg("-f").arg(self.path("forjar.yaml"));
        if args[0] != "validate" {
            cmd.arg("--state-dir").arg(self.path("state"));
        }
        cmd.env("HOME", self.0.path()).env("NO_COLOR", "1");
        cmd.stdin(Stdio::null()).output().unwrap()
    }

    fn repaired(&self) -> bool {
        std::fs::read_to_string(self.path("out")).unwrap() == "good\n"
    }
}

fn text(o: &Output) -> String {
    [&o.stdout[..], &o.stderr[..]]
        .map(String::from_utf8_lossy)
        .join("\n")
}

#[test]
fn a_repair_runs_past_an_unsafe_notify_and_says_so() {
    for key in ["on_success", "on_failure", "on_drift"] {
        for args in REPAIRS {
            let fx = Fx::drifted(&format!("policy:\n  notify:\n    {key}: UNSAFE\n"));
            let said = text(&fx.run(args));
            assert!(
                fx.repaired(),
                "{args:?} with {key} repaired nothing: {said}"
            );
            assert!(!fx.path("ran").exists(), "{args:?} ran the unsafe {key}");
            let named = said
                .lines()
                .any(|l| l.contains("Warning") && l.contains(&format!("policy.notify.{key}")));
            assert!(named, "{args:?}: no warning names {key}: {said}");
        }
    }
}

#[test]
fn an_unsafe_apply_hook_still_refuses_the_repair() {
    for key in ["pre_apply", "post_apply"] {
        for args in REPAIRS {
            let policy = format!("policy:\n  {key}: UNSAFE\n  notify:\n    on_success: UNSAFE\n");
            let fx = Fx::drifted(&policy);
            let out = fx.run(args);
            assert!(!out.status.success(), "{args:?} accepted {key}");
            assert!(text(&out).contains(&format!("policy.{key}")));
            assert!(!fx.repaired() && !fx.path("ran").exists(), "{args:?} {key}");
        }
    }
}

#[test]
fn by_hand_every_unsafe_command_is_still_refused() {
    for key in ["on_success", "on_failure", "on_drift"] {
        let fx = Fx::drifted(&format!("policy:\n  notify:\n    {key}: UNSAFE\n"));
        for args in [&["apply", "--yes"][..], &["validate"]] {
            let out = fx.run(args);
            assert!(!out.status.success(), "{args:?} accepted {key}");
        }
        assert!(!fx.repaired() && !fx.path("ran").exists(), "{key}");
    }
}
