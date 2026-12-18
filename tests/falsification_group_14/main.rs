//! Consolidated falsification test group 14 (10 integration test binaries -> 1).

mod falsification_683_cross_mounts_under_work_root;
mod falsification_714_unsafe_libyaml_ignore_is_bounded;
mod falsification_chrono_0543_ignore_is_bounded;
mod falsification_nightly_gate_is_tag_vs_head;
mod falsification_nightly_linux_legs_need_docker_and_sudo;
mod falsification_nightly_windows_openssl_perl;
mod falsification_no_orphaned_source_files;
mod falsification_no_tracked_file_is_gitignored;
mod falsification_pr_jobs_name_no_arm64_or_host;
mod falsification_quorum_gate_exact_identity;

#[test]
fn every_group_14_module_is_declared_and_exists() {
    use std::collections::BTreeSet;
    let dir = format!(
        "{}/tests/falsification_group_14",
        env!("CARGO_MANIFEST_DIR")
    );
    let on_disk: BTreeSet<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read_dir {dir}: {e}"))
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".rs") && n != "main.rs")
        .map(|n| n.trim_end_matches(".rs").to_string())
        .collect();
    let src = std::fs::read_to_string(format!("{dir}/main.rs")).expect("read main.rs");
    let declared: BTreeSet<String> = src
        .lines()
        .filter_map(|l| l.trim().strip_prefix("mod ")?.strip_suffix(';'))
        .map(str::to_string)
        .collect();
    assert_eq!(
        on_disk, declared,
        "falsification_group_14 modules must match files on disk"
    );
    assert_eq!(on_disk.len(), 10, "expected 10 consolidated modules");
}
