#!/usr/bin/env bash
# .gates/falsify-test.sh - GATE-FLOW-001 A3 falsifier for the test gate.
# Copies full repo snapshot (excluding .git and target) into a scratch dir,
# verifies unmutated control exits 0, then plants a failing unit test in
# src/lib.rs and verifies .gates/run-test.sh exits with exact rc == 1.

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

  local runner='.gates/run-test.sh'
  local rc=0

  if [[ ! -r "${TARGET_FILE}" ]]; then
    printf 'falsify-test: FAIL target unreadable: %s\n' "${TARGET_FILE}" >&2
    exit 2
  fi
  if [[ ! -r "${runner}" ]]; then
    printf 'falsify-test: FAIL runner unreadable: %s\n' "${runner}" >&2
    exit 2
  fi

  if [[ "${DRY_RUN}" -eq 1 ]]; then
    printf 'falsify-test: DRY-RUN runner=%s target=%s mutant=failing-unit-test\n' "${runner}" "${TARGET_FILE}"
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
    printf 'falsify-test: FAIL unmutated control returned rc=%s (expected 0)\n' "${rc}" >&2
    exit 1
  fi

  # Plant failing unit test mutant
  cat >>"${WORK_DIR}/${TARGET_FILE}" <<'EOF'

#[cfg(test)]
#[test]
fn __gate_flow_falsifier_must_fail() {
    assert_eq!(1, 2);
}
EOF

  rc=0
  if bash "${runner}" --manifest-path "${WORK_DIR}/Cargo.toml" >/dev/null 2>&1; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -ne 1 ]]; then
    printf 'falsify-test: FAIL mutant returned rc=%s (expected exact 1)\n' "${rc}" >&2
    exit 1
  fi

  printf 'falsify-test: PASS control green and mutant killed by test gate\n'
  exit 0
}

main "$@"
# mutation: inject failing unit test in forjar src/lib.rs to verify test gate fails with exit 1
