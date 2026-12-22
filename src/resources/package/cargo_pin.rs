//! Pinned-version readback for cargo installs (split out of cargo.rs).

use crate::core::shell_escape::sh_squote;

/// `_fj_verify_pin <run_dir> <names_dir> <pin>`: refuses unless a binary reports the pin
/// as a whole token of its first line. STRICTER than package_check.rs (substring), by design.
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

/// Exact `MAJOR.MINOR.PATCH` only; requirements (`3.48`, `^3.48.0`, `*`) are not read back.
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
    fn exact_pin_shape_and_empty_pin_fail_closed() {
        assert!(is_exact_pin("3.48.0"));
        for v in ["3.48", "^3.48.0", "*", "", "3.48.0-rc.1"] {
            assert!(!is_exact_pin(v), "{v:?}");
        }
        assert!(pin_sites(None).0.is_empty() && pin_sites(Some("3.48")).0.is_empty());
        assert!(!pin_sites(Some("3.48.0")).0.is_empty());
        // An empty pin refuses even when the binary prints only spaces.
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("pmat");
        std::fs::write(&bin, "#!/bin/sh\necho '   '\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let script = format!("{}\n_fj_verify_pin \"$1\" \"$1\" ''", pin_readback_fn());
        let ok = std::process::Command::new("sh")
            .args(["-c", &script, "sh"])
            .arg(d.path())
            .status()
            .unwrap()
            .success();
        assert!(!ok);
    }

    #[test]
    fn exact_pin_counts_exactly_three_parts() {
        // Two parts and four parts are both refused; three parts are accepted
        // for two different versions, so a hardcoded answer fails one of them.
        for v in ["3.48", "3.48.0.1", "1.2"] {
            assert!(!is_exact_pin(v), "{v:?}");
        }
        for v in ["3.48.0", "10.2.15"] {
            assert!(is_exact_pin(v), "{v:?}");
        }
    }

    #[test]
    fn exact_pin_refuses_an_empty_part() {
        // Each input has three parts, so the count check passes and only the
        // emptiness check can refuse it: an empty part at the start, middle or end.
        for v in ["3..0", ".48.0", "3.48.", ".."] {
            assert!(!is_exact_pin(v), "{v:?}");
        }
        for v in ["3.48.1", "0.1.0"] {
            assert!(is_exact_pin(v), "{v:?}");
        }
    }

    #[test]
    fn pin_sites_emit_no_readback_for_a_non_exact_pin() {
        for v in ["3.48.0.1", "3..0", ".48.0", "3.48."] {
            let (hit, staged, installed) = pin_sites(Some(v));
            assert!(
                hit.is_empty() && staged.is_empty() && installed.is_empty(),
                "{v:?}"
            );
        }
        for v in ["10.2.15", "0.1.0"] {
            let (hit, staged, installed) = pin_sites(Some(v));
            for site in [&hit, &staged, &installed] {
                assert!(site.contains("_fj_verify_pin"), "{v:?}");
                assert!(site.contains(v), "{v:?}");
            }
        }
    }
}
