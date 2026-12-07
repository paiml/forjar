#!/usr/bin/env bash
# .gates/falsify-lint.sh - GATE-FLOW-001 A3 falsifier for the lint gate.
# Plants a clippy-denied unused variable in a scratch copy of forjar src/lib.rs
# and verifies .gates/run-lint.sh exits with exact rc == 1.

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

  local runner='.gates/run-lint.sh'
  local rc=0

  if [[ ! -r "${TARGET_FILE}" ]]; then
    printf 'falsify-lint: FAIL target unreadable: %s\n' "${TARGET_FILE}" >&2
    exit 2
  fi
  if [[ ! -r "${runner}" ]]; then
    printf 'falsify-lint: FAIL runner unreadable: %s\n' "${runner}" >&2
    exit 2
  fi

  if [[ "${DRY_RUN}" -eq 1 ]]; then
    printf 'falsify-lint: DRY-RUN runner=%s target=%s mutant=clippy-unused-var\n' "${runner}" "${TARGET_FILE}"
    exit 0
  fi

  WORK_DIR="$(mktemp -d)"
  cp Cargo.toml Cargo.lock rust-toolchain.toml "${WORK_DIR}/"
  cp -R src crates "${WORK_DIR}/"
  if [[ -e .cargo ]]; then cp -R .cargo "${WORK_DIR}/"; fi
  if [[ -e build.rs ]]; then cp build.rs "${WORK_DIR}/"; fi
  if [[ -e build_binding.rs ]]; then cp build_binding.rs "${WORK_DIR}/"; fi
  if [[ -e build_git.rs ]]; then cp build_git.rs "${WORK_DIR}/"; fi
  if [[ -e contracts ]]; then cp -R contracts "${WORK_DIR}/"; fi
  if [[ -e benches ]]; then cp -R benches "${WORK_DIR}/"; fi
  if [[ -e tests ]]; then cp -R tests "${WORK_DIR}/"; fi
  if [[ -e examples ]]; then cp -R examples "${WORK_DIR}/"; fi
  cat >>"${WORK_DIR}/${TARGET_FILE}" <<'EOF'

pub fn __gate_flow_falsifier_clippy_warning() {
    let unused_value = 42_u32;
}
EOF

  rc=0
  if bash "${runner}" --manifest-path "${WORK_DIR}/Cargo.toml" >/dev/null 2>&1; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -ne 1 ]]; then
    printf 'falsify-lint: FAIL mutant returned rc=%s (expected exact 1)\n' "${rc}" >&2
    exit 1
  fi

  printf 'falsify-lint: PASS mutant killed by lint gate\n'
  exit 0
}

main "$@"
# mutation: inject clippy-denied unused variable in forjar src/lib.rs to verify lint gate fails with exit 1
