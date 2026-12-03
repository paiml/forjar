//! The routing check. STUB for the red-first step: accepts everything.
use std::path::Path;

pub const PR_RULE: &str = "pr-clean-room";
pub const CALLER_RULE: &str = "caller-runs-on";
pub const RELEASE_RULE: &str = "release-keeps-clean-room";
pub const JUDGE_RULE: &str = "cannot-judge";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub rule: &'static str,
    pub file: String,
    pub detail: String,
}

pub fn check_dir(_dir: &Path) -> Vec<Finding> {
    Vec::new()
}

pub fn render(findings: &[Finding]) -> String {
    findings
        .iter()
        .map(|f| format!("FAIL {} {}: {}", f.rule, f.file, f.detail))
        .collect::<Vec<_>>()
        .join("\n")
}
