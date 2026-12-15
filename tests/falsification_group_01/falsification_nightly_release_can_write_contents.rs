//! R297/R298a (supersedes forjar#1163): `.github/workflows/nightly.yml` is
//! retired so nightly prereleases can no longer breach DP-5.

use std::path::Path;

#[test]
fn nightly_workflow_is_retired_per_r297_r298a() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/nightly.yml");
    assert!(
        !path.exists(),
        "R297/R298a: .github/workflows/nightly.yml must remain retired (found {})",
        path.display()
    );
}
