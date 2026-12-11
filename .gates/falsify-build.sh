#!/usr/bin/env bash
# .gates/falsify-build.sh - GATE-FLOW-001 A3 falsifier for the build gate.
# Copies full repo snapshot (excluding .git and target) into a scratch dir,
# verifies unmutated control exits 0, then plants a Rust syntax error in
# src/lib.rs and verifies .gates/run-build.sh exits with exact rc == 1.

set -euo pipefail
export LC_ALL=C

TARGET_FILE='src/lib.rs'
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
  while [[ "$#" -gt 0 ]]; do
    case "$1" in
      --dry-run | --self-test)
        DRY_RUN=1
        shift
        ;;
      *)
        usage
        exit 2
        ;;
    esac
  done

  local runner='.gates/run-build.sh'
  local rc=0

  if [[ ! -r "${TARGET_FILE}" ]]; then
    printf 'falsify-build: FAIL target unreadable: %s\n' "${TARGET_FILE}" >&2
    exit 2
  fi
  if [[ ! -r "${runner}" ]]; then
    printf 'falsify-build: FAIL runner unreadable: %s\n' "${runner}" >&2
    exit 2
  fi

  if [[ "${DRY_RUN}" -eq 1 ]]; then
    printf 'falsify-build: DRY-RUN runner=%s target=%s mutant=syntax-error\n' "${runner}" "${TARGET_FILE}"
    exit 0
  fi

  WORK_DIR="$(mktemp -d)"
  tar --exclude='.git' --exclude='./.git' --exclude='target' --exclude='./target' -cf - . | tar -xf - -C "${WORK_DIR}"

  # Unmutated control must pass (rc == 0)
  rc=0
  if bash "${runner}" --manifest-path "${WORK_DIR}/Cargo.toml" >/dev/null 2>&1; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -ne 0 ]]; then
    printf 'falsify-build: FAIL unmutated control returned rc=%s (expected 0)\n' "${rc}" >&2
    exit 1
  fi

  # Plant syntax error mutant
  printf '\nfn __gate_flow_falsifier_syntax_error( {\n' >>"${WORK_DIR}/${TARGET_FILE}"

  rc=0
  if bash "${runner}" --manifest-path "${WORK_DIR}/Cargo.toml" >/dev/null 2>&1; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -ne 1 ]]; then
    printf 'falsify-build: FAIL mutant returned rc=%s (expected exact 1)\n' "${rc}" >&2
    exit 1
  fi

  printf 'falsify-build: PASS control green and mutant killed by build gate\n'
  exit 0
}

main "$@"
# mutation: inject syntax error in forjar src/lib.rs to verify build gate fails with exit 1
