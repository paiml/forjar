#!/usr/bin/env bash
# .gates/run-file-health.sh - GATE-FLOW-001 M4 file-health gate for paiml/forjar.
# Validates Rust source files under src/ (hermetic, no git required):
#   - at least 1 Rust source file checked (anti-vacuity -> exit 2 on 0 files)
#   - no empty (0-byte) source files
#   - no NUL or CR bytes
#   - no hand-written source file exceeding the line budget (default 800 lines;
#     generated_contracts.rs is generated code and exempted)
# Exit contract (GATE-FLOW-001 section 4):
#   0    all checked Rust source files healthy
#   1    one or more file-health defects found
#   2    setup error or zero files checked (anti-vacuity)

set -euo pipefail
export LC_ALL=C

SRC_DIR='src'
MAX_LINES=800
DO_SELF_TEST=0
SELF_TEST_TMP=''

cleanup_tmp() {
  if [[ -n "${SELF_TEST_TMP}" ]]; then
    rm -rf "${SELF_TEST_TMP:?}"
  fi
}
trap cleanup_tmp EXIT

usage() {
  printf 'usage: %s [--dir <src-dir>] [--max-lines <n>] [--self-test]\n' "$0" >&2
}

check_rs_file() {
  local fpath="$1"
  local max_cnt="$2"
  local line_cnt=0

  if [[ ! -s "${fpath}" ]]; then
    printf 'file-health: FAIL %s: empty source file\n' "${fpath}" >&2
    return 1
  fi

  if ! LC_ALL=C tr -d '\000\r' <"${fpath}" | cmp -s - "${fpath}"; then
    printf 'file-health: FAIL %s: NUL or CR byte forbidden\n' "${fpath}" >&2
    return 1
  fi

  line_cnt="$(wc -l <"${fpath}")"
  if [[ "${line_cnt}" -gt "${max_cnt}" ]]; then
    printf 'file-health: FAIL %s: %s lines exceeds max %s\n' "${fpath}" "${line_cnt}" "${max_cnt}" >&2
    return 1
  fi

  return 0
}

run_file_health() {
  local dir="$1"
  local max_cnt="$2"
  local checked=0
  local failed=0
  local f=''
  local base=''

  if [[ ! -d "${dir}" || ! -r "${dir}" ]]; then
    printf 'file-health: setup error: directory missing or unreadable: %s\n' "${dir}" >&2
    return 2
  fi
  if [[ ! "${max_cnt}" =~ ^[1-9][0-9]*$ ]]; then
    printf 'file-health: setup error: invalid max-lines: %s\n' "${max_cnt}" >&2
    return 2
  fi

  while IFS= read -r -d '' f; do
    base="${f##*/}"
    if [[ "${base}" == 'generated_contracts.rs' ]]; then
      continue
    fi
    if [[ ! -r "${f}" ]]; then
      printf 'file-health: setup error: unreadable source file: %s\n' "${f}" >&2
      return 2
    fi
    checked=$((checked + 1))
    if ! check_rs_file "${f}" "${max_cnt}"; then
      failed=$((failed + 1))
    fi
  done < <(find "${dir}" -type f -name '*.rs' -print0)

  if [[ "${checked}" -eq 0 ]]; then
    printf 'file-health: setup error: zero Rust source files in %s\n' "${dir}" >&2
    return 2
  fi
  if [[ "${failed}" -ne 0 ]]; then
    printf 'file-health: RED (%s/%s files failed)\n' "${failed}" "${checked}" >&2
    return 1
  fi
  printf 'file-health: GREEN (%s files checked, max <= %s lines)\n' "${checked}" "${max_cnt}"
  return 0
}

run_self_test() {
  local st_rc=0
  local i=0

  SELF_TEST_TMP="$(mktemp -d)"
  mkdir -p "${SELF_TEST_TMP}/ok" "${SELF_TEST_TMP}/oversized" "${SELF_TEST_TMP}/emptyfile" "${SELF_TEST_TMP}/crfile" "${SELF_TEST_TMP}/zerofiles"

  printf 'const OK_VAL: u32 = 1;\n' >"${SELF_TEST_TMP}/ok/lib.rs"

  i=0
  while [[ "${i}" -lt 12 ]]; do
    printf 'const LINE_%s: u32 = %s;\n' "${i}" "${i}" >>"${SELF_TEST_TMP}/oversized/big.rs"
    i=$((i + 1))
  done

  : >"${SELF_TEST_TMP}/emptyfile/empty.rs"
  printf 'const CR_VAL: u32 = 1;\r\n' >"${SELF_TEST_TMP}/crfile/cr.rs"

  if ! run_file_health "${SELF_TEST_TMP}/ok" 10 >/dev/null 2>&1; then
    printf 'run-file-health.sh self-test FAIL: valid src dir rejected\n' >&2
    return 1
  fi

  st_rc=0
  if run_file_health "${SELF_TEST_TMP}/oversized" 10 >/dev/null 2>&1; then
    st_rc=0
  else
    st_rc=$?
  fi
  if [[ "${st_rc}" -ne 1 ]]; then
    printf 'run-file-health.sh self-test FAIL: oversized file returned %s (expected 1)\n' "${st_rc}" >&2
    return 1
  fi

  st_rc=0
  if run_file_health "${SELF_TEST_TMP}/emptyfile" 10 >/dev/null 2>&1; then
    st_rc=0
  else
    st_rc=$?
  fi
  if [[ "${st_rc}" -ne 1 ]]; then
    printf 'run-file-health.sh self-test FAIL: empty file returned %s (expected 1)\n' "${st_rc}" >&2
    return 1
  fi

  st_rc=0
  if run_file_health "${SELF_TEST_TMP}/crfile" 10 >/dev/null 2>&1; then
    st_rc=0
  else
    st_rc=$?
  fi
  if [[ "${st_rc}" -ne 1 ]]; then
    printf 'run-file-health.sh self-test FAIL: CR file returned %s (expected 1)\n' "${st_rc}" >&2
    return 1
  fi

  st_rc=0
  if run_file_health "${SELF_TEST_TMP}/zerofiles" 10 >/dev/null 2>&1; then
    st_rc=0
  else
    st_rc=$?
  fi
  if [[ "${st_rc}" -ne 2 ]]; then
    printf 'run-file-health.sh self-test FAIL: zero-file dir returned %s (expected 2)\n' "${st_rc}" >&2
    return 1
  fi

  rm -rf "${SELF_TEST_TMP:?}"
  SELF_TEST_TMP=''
  printf 'run-file-health.sh self-test PASS\n'
  return 0
}

main() {
  while [[ "$#" -gt 0 ]]; do
    case "$1" in
      --dir)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 2
        fi
        SRC_DIR="$2"
        shift 2
        ;;
      --max-lines)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 2
        fi
        MAX_LINES="$2"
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

  run_file_health "${SRC_DIR}" "${MAX_LINES}"
}

main "$@"
