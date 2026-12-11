//! Pinned-version readback for cargo installs (split out of cargo.rs).

use crate::core::shell_escape::sh_squote;

/// `_fj_verify_pin <run_dir> <names_dir> <pin>`: read the installed binaries
/// back before the install is recorded as converged.
///
/// `cargo install` exiting 0 is not evidence that the declared `version:` is
/// on disk. The binary that lands can report another version (a poisoned cache
/// entry, a stale staging dir), and the registry would then record a version
/// the binary does not report. The rule mirrors the check script: at least one
/// of the crate's binaries must report the pin, and a binary that reports
/// nothing is skipped. Apply and check therefore cannot disagree.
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
  if [ "$_fjv_seen" = 1 ]; then return 0; fi
  echo "ERROR: no binary in $1 reports the pinned version $3; refusing to converge" >&2
  return 1
}"#
}

/// Readback calls as `(hit, staged, installed)`; each runs before the install is
/// cached or recorded. An unpinned crate has none.
pub(super) fn pin_sites(version: Option<&str>) -> (String, String, String) {
    match version {
        Some(v) => {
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
        None => (String::new(), String::new(), String::new()),
    }
}
