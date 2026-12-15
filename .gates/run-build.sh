#!/usr/bin/env bash
# .gates/run-build.sh - GATE-FLOW-001 M4 build gate wrapper for paiml/forjar.
# Maps cargo check exit codes to GATE-FLOW-001 section 4 contract:
#   0    pass
#   1    compile defect (cargo rc 101)
#   2    setup or environment fault (missing cargo/manifest or other non-zero)

set -euo pipefail
export LC_ALL=C
export CARGO_INCREMENTAL=0

MANIFEST_PATH='Cargo.toml'
DO_SELF_TEST=0

usage() {
  printf 'usage: %s [--manifest-path <path>] [--self-test]\n' "$0" >&2
}

run_build() {
  local mpath="$1"
  local rc=0

  if ! command -v cargo >/dev/null 2>&1; then
    printf 'build: setup error: cargo not found on PATH\n' >&2
    return 2
  fi
  if [[ ! -r "${mpath}" ]]; then
    printf 'build: setup error: manifest unreadable: %s\n' "${mpath}" >&2
    return 2
  fi

  if cargo check --workspace --locked --manifest-path "${mpath}"; then
    rc=0
  else
    rc=$?
  fi

  if [[ "${rc}" -eq 0 ]]; then
    return 0
  fi
  if [[ "${rc}" -eq 101 ]]; then
    return 1
  fi
  printf 'build: setup error: unexpected cargo exit %s\n' "${rc}" >&2
  return 2
}

run_self_test() {
  local rc=0
  if run_build 'nonexistent-forjar-dir/Cargo.toml' >/dev/null 2>&1; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -ne 2 ]]; then
    printf 'run-build.sh self-test FAIL: missing manifest returned %s (expected 2)\n' "${rc}" >&2
    return 1
  fi
  printf 'run-build.sh self-test PASS\n'
  return 0
}

main() {
  while [[ "$#" -gt 0 ]]; do
    case "$1" in
      --manifest-path)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 2
        fi
        MANIFEST_PATH="$2"
        shift 2
        ;;
      --self-test)
        DO_SELF_TEST=1
        shift
        ;;
      *)
        usage
        exit 2
        ;;
    esac
  done

  if [[ "${DO_SELF_TEST}" -eq 1 ]]; then
    run_self_test
    exit $?
  fi

  run_build "${MANIFEST_PATH}"
}

main "$@"
