#!/usr/bin/env bash
# .gates/run-lint.sh - GATE-FLOW-001 M4 lint gate wrapper for paiml/forjar (section 4.2).
# Runs:
#   1) cargo clippy --workspace --all-targets --locked --manifest-path <path> -- -D warnings
#   2) cargo fmt --all --manifest-path <path> -- --check
#   3) bashrs lint on .gates/*.sh
#   4) admit-static.sh (fail-closed exit 2 if missing/unreadable)
#   5) gate-render.sh renders the manifest to /dev/null, as no rendered workflow
#      is committed (fail-closed exit 2 if the renderer is missing/unreadable)
# Exit contract (GATE-FLOW-001 section 4):
#   0    all checks passed
#   1    lint, format, bashrs, admission, or render defect
#   2    setup or environment fault (missing tool or unreadable input)

set -euo pipefail
export LC_ALL=C
export CARGO_INCREMENTAL=0

MANIFEST_PATH='Cargo.toml'
ADMIT_PATH="${ADMIT_BIN:-.gates/admit-static.sh}"
RENDER_PATH="${RENDER_BIN:-.gates/gate-render.sh}"
OWNERS_PATH="${OWNERS_FILE:-.gates/owners.txt}"
DO_SELF_TEST=0

usage() {
  printf 'usage: %s [--manifest-path <path>] [--admit <path>] [--render <path>] [--owners <path>] [--self-test]\n' "$0" >&2
}

run_lint() {
  local mpath="$1"
  local admit_p="$2"
  local render_p="$3"
  local owners_p="$4"
  local rc=0
  local sh_count=0
  local sh_file=''

  if ! command -v cargo >/dev/null 2>&1; then
    printf 'lint: setup error: cargo not found on PATH\n' >&2
    return 2
  fi
  if ! cargo clippy --version >/dev/null 2>&1; then
    printf 'lint: setup error: cargo clippy not available\n' >&2
    return 2
  fi
  if ! cargo fmt --version >/dev/null 2>&1; then
    printf 'lint: setup error: cargo fmt not available\n' >&2
    return 2
  fi
  if ! command -v bashrs >/dev/null 2>&1; then
    printf 'lint: setup error: bashrs not found on PATH\n' >&2
    return 2
  fi
  if [[ ! -r "${mpath}" ]]; then
    printf 'lint: setup error: manifest unreadable: %s\n' "${mpath}" >&2
    return 2
  fi

  # 1) clippy -D warnings (workspace + all targets)
  rc=0
  if cargo clippy --workspace --all-targets --locked --manifest-path "${mpath}" -- -D warnings; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -eq 101 ]]; then
    return 1
  fi
  if [[ "${rc}" -ne 0 ]]; then
    printf 'lint: setup error: unexpected cargo clippy exit %s\n' "${rc}" >&2
    return 2
  fi

  # 2) rustfmt --all -- --check
  rc=0
  if cargo fmt --all --manifest-path "${mpath}" -- --check; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -eq 1 ]]; then
    return 1
  fi
  if [[ "${rc}" -ne 0 ]]; then
    printf 'lint: setup error: unexpected cargo fmt exit %s\n' "${rc}" >&2
    return 2
  fi

  # 3) bashrs lint on M4 gate runner, falsifier, and manifest test scripts
  shopt -s nullglob
  local -a gate_scripts=(.gates/run-*.sh .gates/falsify-*.sh .gates/forjar-manifest-test.sh)
  shopt -u nullglob
  for sh_file in "${gate_scripts[@]}"; do
    if [[ ! -r "${sh_file}" ]]; then
      printf 'lint: setup error: script unreadable: %s\n' "${sh_file}" >&2
      return 2
    fi
    sh_count=$((sh_count + 1))
    if ! bashrs lint "${sh_file}" >/dev/null 2>&1; then
      printf 'lint: FAIL bashrs lint on %s\n' "${sh_file}" >&2
      return 1
    fi
  done
  if [[ "${sh_count}" -eq 0 ]]; then
    printf 'lint: setup error: zero M4 gate scripts found\n' >&2
    return 2
  fi

  # 4) static admission (fail closed if missing/unreadable)
  if [[ ! -r "${admit_p}" ]]; then
    printf 'lint: setup error: admit-static.sh missing or unreadable: %s\n' "${admit_p}" >&2
    return 2
  fi
  if [[ ! -r "${owners_p}" ]]; then
    printf 'lint: setup error: owners roster missing or unreadable: %s\n' "${owners_p}" >&2
    return 2
  fi
  rc=0
  if bash "${admit_p}" --manifest .gates/gates.yaml --owners "${owners_p}" --scripts-dir .; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -eq 1 ]]; then
    return 1
  fi
  if [[ "${rc}" -ne 0 ]]; then
    return 2
  fi

  # 5) the manifest must render (fail closed if the renderer is missing/unreadable)
  if [[ ! -r "${render_p}" ]]; then
    printf 'lint: setup error: gate-render.sh missing or unreadable: %s\n' "${render_p}" >&2
    return 2
  fi
  rc=0
  if bash "${render_p}" --manifest .gates/gates.yaml --out-must /dev/null; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -eq 1 ]]; then
    return 1
  fi
  if [[ "${rc}" -ne 0 ]]; then
    return 2
  fi

  return 0
}

run_self_test() {
  local rc=0
  if run_lint 'nonexistent-forjar-dir/Cargo.toml' "${ADMIT_PATH}" "${RENDER_PATH}" "${OWNERS_PATH}" >/dev/null 2>&1; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -ne 2 ]]; then
    printf 'run-lint.sh self-test FAIL: missing manifest returned %s (expected 2)\n' "${rc}" >&2
    return 1
  fi
  printf 'run-lint.sh self-test PASS\n'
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
      --admit)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 2
        fi
        ADMIT_PATH="$2"
        shift 2
        ;;
      --render)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 2
        fi
        RENDER_PATH="$2"
        shift 2
        ;;
      --owners)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 2
        fi
        OWNERS_PATH="$2"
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

  run_lint "${MANIFEST_PATH}" "${ADMIT_PATH}" "${RENDER_PATH}" "${OWNERS_PATH}"
}

main "$@"
