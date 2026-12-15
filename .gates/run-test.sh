#!/usr/bin/env bash
# .gates/run-test.sh - GATE-FLOW-001 M4 test gate wrapper for paiml/forjar.
# Maps cargo nextest run exit codes to GATE-FLOW-001 section 4 contract:
#   0    pass
#   1    test or compile defect (nextest rc 100 or cargo rc 101)
#   2    setup or environment fault (missing cargo/nextest/manifest or other non-zero)

set -euo pipefail
export LC_ALL=C
export CARGO_INCREMENTAL=0

MANIFEST_PATH='Cargo.toml'
DO_SELF_TEST=0

usage() {
  printf 'usage: %s [--manifest-path <path>] [--self-test]\n' "$0" >&2
}

run_test() {
  local mpath="$1"
  local rc=0

  if ! command -v cargo >/dev/null 2>&1; then
    printf 'test: setup error: cargo not found on PATH\n' >&2
    return 2
  fi
  if ! cargo nextest --version >/dev/null 2>&1; then
    printf 'test: setup error: cargo nextest not available\n' >&2
    return 2
  fi
  if [[ ! -r "${mpath}" ]]; then
    printf 'test: setup error: manifest unreadable: %s\n' "${mpath}" >&2
    return 2
  fi

  if cargo nextest run --workspace --locked --manifest-path "${mpath}"; then
    rc=0
  else
    rc=$?
  fi

  if [[ "${rc}" -eq 0 ]]; then
    return 0
  fi
  if [[ "${rc}" -eq 100 || "${rc}" -eq 101 ]]; then
    return 1
  fi
  printf 'test: setup error: unexpected cargo nextest exit %s\n' "${rc}" >&2
  return 2
}

run_self_test() {
  local rc=0
  if run_test 'nonexistent-forjar-dir/Cargo.toml' >/dev/null 2>&1; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -ne 2 ]]; then
    printf 'run-test.sh self-test FAIL: missing manifest returned %s (expected 2)\n' "${rc}" >&2
    return 1
  fi
  printf 'run-test.sh self-test PASS\n'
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

  run_test "${MANIFEST_PATH}"
}

main "$@"
