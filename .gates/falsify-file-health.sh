#!/usr/bin/env bash
# .gates/falsify-file-health.sh - GATE-FLOW-001 A3 falsifier for the file-health gate.
# Verifies unmutated control passes (rc == 0), then plants an oversized Rust
# source file (> 800 lines) in a scratch directory and verifies
# .gates/run-file-health.sh exits with exact rc == 1.

set -euo pipefail
export LC_ALL=C

RUNNER_SCRIPT='.gates/run-file-health.sh'
DRY_RUN=0
WORK_DIR=''

cleanup_work() {
  if [[ -n "${WORK_DIR}" ]]; then
    rm -rf "${WORK_DIR:?}"
  fi
}
trap cleanup_work EXIT

usage() {
  printf 'usage: %s [--dry-run | --self-test]\n' "$0" >&2
}

main() {
  local rc=0
  local i=0

  while [[ "$#" -gt 0 ]]; do
    case "$1" in
      --dry-run)
        DRY_RUN=1
        shift
        ;;
      --self-test)
        DRY_RUN=0
        shift
        ;;
      *)
        usage
        exit 2
        ;;
    esac
  done

  if [[ ! -r "${RUNNER_SCRIPT}" ]]; then
    printf 'falsify-file-health: FAIL runner unreadable: %s\n' "${RUNNER_SCRIPT}" >&2
    exit 2
  fi

  if [[ "${DRY_RUN}" -eq 1 ]]; then
    printf 'falsify-file-health: DRY-RUN runner=%s mutant=oversized-rs-file\n' "${RUNNER_SCRIPT}"
    exit 0
  fi

  WORK_DIR="$(mktemp -d)"
  printf 'const CONTROL_LINE: u32 = 1;\n' >"${WORK_DIR}/healthy.rs"

  # Unmutated control must pass (rc == 0)
  rc=0
  if bash "${RUNNER_SCRIPT}" --dir "${WORK_DIR}" >/dev/null 2>&1; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -ne 0 ]]; then
    printf 'falsify-file-health: FAIL unmutated control returned rc=%s (expected 0)\n' "${rc}" >&2
    exit 1
  fi

  while [[ "${i}" -lt 805 ]]; do
    printf 'const MUTANT_LINE_%s: u32 = %s;\n' "${i}" "${i}" >>"${WORK_DIR}/oversized.rs"
    i=$((i + 1))
  done

  rc=0
  if bash "${RUNNER_SCRIPT}" --dir "${WORK_DIR}" >/dev/null 2>&1; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -ne 1 ]]; then
    printf 'falsify-file-health: FAIL mutant returned rc=%s (expected exact 1)\n' "${rc}" >&2
    exit 1
  fi

  printf 'falsify-file-health: PASS control green and mutant killed by file-health gate\n'
  exit 0
}

main "$@"
# mutation: inject oversized Rust source file in scratch dir to verify file-health gate fails with exit 1
