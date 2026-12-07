//! forjar#1743 Neon FAIL (head 0423afe8): the dogfood lib falsifiers were
//! standalone, so no `cargo test` run ever executed them. This runs
//! `scripts/dogfood/test-lib-neon-1743.sh` (store trap chaining under set -e,
//! empty merge verdict on a real head, empty PR number, NUL field, empty source)
//! and fails on any red case.
#![cfg(unix)]

use std::path::Path;

#[test]
fn neon_1743_dogfood_lib_falsifiers_all_pass() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = root.join("scripts/dogfood/test-lib-neon-1743.sh");
    let out = std::process::Command::new("bash")
        .arg(&script)
        .current_dir(root)
        .output()
        .expect("bash must run the dogfood falsifier");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "neon-1743 falsifier red:\n{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("fail=0"),
        "falsifier did not report fail=0:\n{stdout}"
    );
}
