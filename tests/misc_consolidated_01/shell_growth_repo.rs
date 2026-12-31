//! A tiny repository in a temp folder, and `forjar shell-growth` run on it.

use forjar::core::gitenv::git_in;
use std::process::{Command, Output};

pub struct Repo {
    pub dir: tempfile::TempDir,
}

impl Repo {
    /// A repository whose tag `base` holds these files.
    pub fn new(files: &[(&str, &str)]) -> Self {
        let repo = Self {
            dir: tempfile::tempdir().expect("temp folder"),
        };
        repo.git(&["init", "-q"]);
        repo.write(files);
        repo.commit();
        repo.git(&["tag", "base"]);
        repo
    }

    pub fn git(&self, args: &[&str]) {
        let status = git_in(self.dir.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .status()
            .expect("git runs");
        assert!(status.success(), "git {args:?}");
    }

    pub fn write(&self, files: &[(&str, &str)]) {
        for (name, content) in files {
            let path = self.dir.path().join(name);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
            std::fs::write(path, content).expect("write");
        }
    }

    pub fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", "c"]);
    }

    /// `forjar shell-growth --repo <this> <args>`.
    pub fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_forjar"))
            .args(["shell-growth", "--repo"])
            .arg(self.dir.path())
            .args(args)
            .output()
            .expect("forjar runs")
    }

    /// Exit code and stdout of `--base base`.
    pub fn judged(&self) -> (i32, String) {
        let out = self.run(&["--base", "base"]);
        let code = out.status.code().expect("exit code");
        (code, String::from_utf8_lossy(&out.stdout).into_owned())
    }
}
