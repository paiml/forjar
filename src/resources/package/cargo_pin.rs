//! Pinned-version readback for cargo installs (split out of cargo.rs).

use crate::core::shell_escape::sh_squote;

/// `_fj_verify_pin <run_dir> <names_dir> <pin>`: read the installed binaries
/// back before the install is recorded as converged.
///
/// `cargo install` exiting 0 is not evidence that the declared `version:` is
/// on disk, so an exact pin is read back before the install is recorded. This
/// readback is intentionally STRICTER than the check script (package_check.rs,
/// a substring match): whole token, first line only. A prerelease or
/// build-suffixed binary is refused at apply, so apply and check can disagree.
pub(super) fn pin_readback_fn() -> &'static str {
    r#"_fj_verify_pin() {
  # $1 = directory the binaries are run from, $2 = directory that names them,
  # $3 = the declared version.
  _fjv_seen=0
  for _fjv_src in "$2"/*; do
    [ -f "$_fjv_src" ] || continue
    _fjv_b=$(basename "$_fjv_src")
    _fjv_v=$("$1/$_fjv_b" --version 2>/dev/null) || _fjv_v=""
    if [ -z "$_fjv_v" ]; then
      case "$_fjv_b" in cargo-*) _fjv_v=$("$1/$_fjv_b" "${_fjv_b#cargo-}" --version 2>/dev/null) || _fjv_v="" ;; esac
    fi
    [ -n "$_fjv_v" ] || continue
    # Whole token on the first line only: "3.48.0-rc.1", "3.48.01" and a pin named on line 2 do not match.
    _fjv_l=" $(printf '%s\n' "$_fjv_v" | head -n 1 | tr -s ' \t' ' ') "
    case "$_fjv_l" in *" $3 "*|*" v$3 "*) _fjv_seen=1 ;; esac
  done
  if [ "$_fjv_seen" = 1 ] && [ -n "$3" ]; then return 0; fi
  echo "ERROR: no binary in $1 reports the pinned version $3; refusing to converge" >&2
  return 1
}"#
}

/// True only for a plain `MAJOR.MINOR.PATCH` pin. Requirements (`3.48`, `^3.48.0`,
/// `*`) and prerelease or build forms are not read back, as before this fix.
fn is_exact_pin(v: &str) -> bool {
    let p: Vec<&str> = v.split('.').collect();
    p.len() == 3
        && p.iter()
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

/// Readback calls as `(hit, staged, installed)`; each runs before the install is
/// cached or recorded. An unpinned crate, or a non-exact pin, has none.
pub(super) fn pin_sites(version: Option<&str>) -> (String, String, String) {
    match version {
        Some(v) if is_exact_pin(v) => {
            let q = sh_squote(v);
            (
                format!(
                    "if ! _fj_verify_pin \"$_CARGO_BIN\" \"$_CACHE_DIR/bin\" {q}; then\nrm -rf \"$_CACHE_DIR\"\necho 'HINT: removed the cache entry; re-run to rebuild' >&2\nexit 1\nfi"
                ),
                format!(
                    "if ! _fj_verify_pin \"$_STAGING/bin\" \"$_STAGING/bin\" {q}; then\nrm -rf \"$_STAGING\"\nexit 1\nfi"
                ),
                format!(
                    "if ! _fj_verify_pin \"$_CARGO_BIN\" \"$_STAGING/bin\" {q}; then\nrm -rf \"$_STAGING\"\nexit 1\nfi"
                ),
            )
        }
        _ => (String::new(), String::new(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn only_a_plain_major_minor_patch_is_an_exact_pin() {
        for (v, exact) in [
            ("3.48.0", true),
            ("3.48", false),
            ("^3.48.0", false),
            ("*", false),
            ("", false),
            ("3.48.0-rc.1", false),
        ] {
            assert_eq!(is_exact_pin(v), exact, "{v:?}");
        }
    }

    #[test]
    fn empty_pin_refuses_even_when_the_binary_prints_only_spaces() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("pmat");
        std::fs::write(&bin, "#!/bin/sh\necho '   '\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let script = format!("{}\n_fj_verify_pin \"$1\" \"$1\" ''", pin_readback_fn());
        let st = std::process::Command::new("sh")
            .arg("-c")
            .arg(script)
            .arg("sh")
            .arg(dir.path())
            .status()
            .unwrap();
        assert!(!st.success());
    }
}
