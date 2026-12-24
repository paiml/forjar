#!/usr/bin/env bash
# .gates/forjar-manifest-test.sh - GATE-FLOW-001 M4 verification suite for paiml/forjar.
# Validates .gates/gates.yaml, exact per-gate budgets, falsifiers (live and
# hermetic stub-cargo end-to-end), runner scripts, the must-pass.yml text that
# gate-render.sh renders into a temporary directory (none is committed),
# live file-health check, and fail-closed cross-tool admission/render checks.

set -euo pipefail
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
export LC_ALL=C

MANIFEST='.gates/gates.yaml'
WORKFLOW=''
OWNERS='.gates/owners.txt'
ADMIT_BIN=''
RENDER_BIN=''
SKIP_EXTERNAL_TOOLS=0
DO_SELF_TEST=0

PASS_COUNT=0
FAIL_COUNT=0
TMP_DIR=''

cleanup_tmp() {
  if [[ -n "${TMP_DIR}" ]]; then
    rm -rf "${TMP_DIR:?}"
  fi
}
trap cleanup_tmp EXIT

usage() {
  printf 'usage: %s [--admit <path>] [--render <path>] [--owners <path>] [--skip-external-tools] [--self-test]\n' "$0" >&2
}

ok() {
  PASS_COUNT=$((PASS_COUNT + 1))
  printf 'PASS: %s\n' "$1"
}

fail() {
  FAIL_COUNT=$((FAIL_COUNT + 1))
  printf 'FAIL: %s\n' "$1" >&2
}

owner_exists() {
  local want="$1"
  local roster="$2"
  local line=''
  while IFS= read -r line || [[ -n "${line}" ]]; do
    line="${line%%#*}"
    while [[ "${line}" == ' '* ]]; do
      line="${line# }"
    done
    while [[ "${line}" == *' ' ]]; do
      line="${line% }"
    done
    if [[ -n "${line}" && "${line}" == "${want}" ]]; then
      return 0
    fi
  done <"${roster}"
  return 1
}

check_manifest() {
  local man="$1"
  local roster="$2"
  local raw_len=0
  local nonul_len=0
  local bad_ctrl=''
  local hdr_repo=''
  local hdr_runner=''
  local hdr_tool=''
  local hdr_inert=''
  local in_gate_sec=0
  local must_count=0
  local must_sum=0
  local cur_id=''
  local cur_kind=''
  local cur_budget=''
  local cur_owner=''
  local cur_andon=''
  local cur_falsifier=''
  local budget_build=''
  local budget_test=''
  local budget_lint=''
  local budget_fh=''
  local seen_ids=' '
  local line=''
  local key=''
  local val=''
  local bad_gate=0

  if [[ ! -r "${man}" ]]; then
    fail "manifest unreadable: ${man}"
    return 1
  fi
  if [[ ! -r "${roster}" ]]; then
    fail "owners roster unreadable: ${roster}"
    return 1
  fi

  raw_len="$(wc -c <"${man}")"
  nonul_len="$(LC_ALL=C tr -d '\000' <"${man}" | wc -c)"
  bad_ctrl="$(LC_ALL=C tr -d '\012\040-\176' <"${man}")"
  if [[ "${raw_len}" -ne "${nonul_len}" || -n "${bad_ctrl}" ]]; then
    fail 'manifest must be strict printable ASCII (no NUL/CR/tab/non-ASCII)'
  else
    ok 'manifest is strict printable ASCII'
  fi

  while IFS= read -r line || [[ -n "${line}" ]]; do
    case "${line}" in
      '' | '#'*) continue ;;
      *) ;;
    esac

    if [[ "${in_gate_sec}" -eq 0 ]]; then
      if [[ "${line}" == 'gates:' ]]; then
        in_gate_sec=1
        continue
      fi
      key="${line%%: *}"
      val="${line#*: }"
      case "${key}" in
        repo) hdr_repo="${val}" ;;
        runner_owner) hdr_runner="${val}" ;;
        tool_owner) hdr_tool="${val}" ;;
        inert) hdr_inert="${val}" ;;
        *) ;;
      esac
      continue
    fi

    if [[ "${line}" == '- id: '* ]]; then
      if [[ -n "${cur_id}" ]]; then
        seen_ids="${seen_ids}${cur_id} "
        if [[ "${cur_kind}" == 'must' ]]; then
          must_count=$((must_count + 1))
          must_sum=$((must_sum + cur_budget))
        fi
        case "${cur_id}" in
          build) budget_build="${cur_budget}" ;;
          test) budget_test="${cur_budget}" ;;
          lint) budget_lint="${cur_budget}" ;;
          file-health) budget_fh="${cur_budget}" ;;
          *) ;;
        esac
        if [[ "${cur_budget}" -lt 1 || "${cur_budget}" -gt 300 ]]; then
          bad_gate=1
        fi
        if ! owner_exists "${cur_owner}" "${roster}" || ! owner_exists "${cur_andon}" "${roster}"; then
          bad_gate=1
        fi
      fi
      cur_id="${line#- id: }"
      cur_kind=''
      cur_budget=''
      cur_owner=''
      cur_andon=''
      cur_falsifier=''
      continue
    fi

    if [[ "${line}" == '  '* ]]; then
      line="${line#  }"
      key="${line%%: *}"
      val="${line#*: }"
      case "${key}" in
        kind) cur_kind="${val}" ;;
        budget_s) cur_budget="${val}" ;;
        owner) cur_owner="${val}" ;;
        andon) cur_andon="${val}" ;;
        falsifier) cur_falsifier="${val}" ;;
        *) ;;
      esac
    fi
  done <"${man}"

  if [[ -n "${cur_id}" ]]; then
    seen_ids="${seen_ids}${cur_id} "
    if [[ "${cur_kind}" == 'must' ]]; then
      must_count=$((must_count + 1))
      must_sum=$((must_sum + cur_budget))
    fi
    case "${cur_id}" in
      build) budget_build="${cur_budget}" ;;
      test) budget_test="${cur_budget}" ;;
      lint) budget_lint="${cur_budget}" ;;
      file-health) budget_fh="${cur_budget}" ;;
      *) ;;
    esac
    if [[ "${cur_budget}" -lt 1 || "${cur_budget}" -gt 300 ]]; then
      bad_gate=1
    fi
    if ! owner_exists "${cur_owner}" "${roster}" || ! owner_exists "${cur_andon}" "${roster}"; then
      bad_gate=1
    fi
  fi

  if [[ "${hdr_repo}" == 'paiml/forjar' && "${hdr_runner}" == 'infra-cop' && "${hdr_tool}" == 'forjar-cop' ]]; then
    ok 'manifest header repo/runner_owner/tool_owner match spec'
  else
    fail "manifest header mismatch: repo=${hdr_repo} runner=${hdr_runner} tool=${hdr_tool}"
  fi

  if owner_exists "${hdr_runner}" "${roster}" && owner_exists "${hdr_tool}" "${roster}"; then
    ok 'manifest runner_owner and tool_owner exist in roster'
  else
    fail "manifest header owner not in roster: runner=${hdr_runner} tool=${hdr_tool}"
  fi

  if [[ "${hdr_inert}" == 'LICENSE* .gitignore' ]]; then
    ok 'manifest inert matches PC3 allowlist'
  else
    fail "manifest inert mismatch: ${hdr_inert}"
  fi

  if [[ "${must_count}" -eq 4 ]]; then
    ok 'manifest has exactly 4 must gates'
  else
    fail "expected 4 must gates, got ${must_count}"
  fi

  if [[ "${budget_build}" == '120' && "${budget_test}" == '210' && "${budget_lint}" == '240' && "${budget_fh}" == '30' ]]; then
    ok 'manifest per-gate budgets match spec (build=120 test=210 lint=240 file-health=30)'
  else
    fail "per-gate budget mismatch: build=${budget_build} test=${budget_test} lint=${budget_lint} file-health=${budget_fh}"
  fi

  if [[ "${must_sum}" -eq 600 ]]; then
    ok 'manifest must budget sum == 600s'
  else
    fail "expected must budget sum 600, got ${must_sum}"
  fi

  if [[ "${bad_gate}" -eq 0 ]]; then
    ok 'all gates within 1..300s budget and valid roster owners/andons'
  else
    fail 'one or more gates failed budget or roster owner/andon check'
  fi

  local req_id=''
  local missing_id_str=''
  for req_id in build test lint file-health; do
    case "${seen_ids}" in
      *" ${req_id} "*) ;;
      *) missing_id_str="${missing_id_str}${req_id} " ;;
    esac
  done
  if [[ -z "${missing_id_str}" ]]; then
    ok 'manifest contains build, test, lint, file-health'
  else
    fail "manifest missing gates: ${missing_id_str}"
  fi
}

check_falsifier_file() {
  local fpath="$1"
  local last_line=''
  local mut_body=''

  if [[ ! -x "${fpath}" ]]; then
    fail "falsifier not executable: ${fpath}"
    return 1
  fi
  if ! bash -n "${fpath}" >/dev/null 2>&1; then
    fail "falsifier syntax error: ${fpath}"
    return 1
  fi

  last_line="$(tail -n 1 "${fpath}")"
  if [[ "${last_line}" != '# mutation: '* ]]; then
    fail "falsifier does not end in '# mutation: ': ${fpath}"
    return 1
  fi
  mut_body="${last_line#\# mutation: }"
  if [[ "${#mut_body}" -lt 8 ]]; then
    fail "falsifier mutation comment < 8 chars: ${fpath}"
    return 1
  fi

  if ! bash "${fpath}" --dry-run >/dev/null 2>&1; then
    fail "falsifier --dry-run failed: ${fpath}"
    return 1
  fi
  ok "falsifier valid and --dry-run passes: ${fpath}"
}

check_workflow() {
  local wf="$1"

  if [[ ! -r "${wf}" ]]; then
    fail "workflow unreadable: ${wf}"
    return 1
  fi

  if grep -Eq '^  workflow_dispatch:' "${wf}" && grep -Eq '^  push:' "${wf}" && grep -Eq '^    branches:' "${wf}" && grep -Eq '^      - main$' "${wf}"; then
    ok 'must-pass.yml has workflow_dispatch and push on main triggers'
  else
    fail 'must-pass.yml missing workflow_dispatch or push-on-main trigger'
  fi

  if grep -Fq 'persist-credentials: false' "${wf}"; then
    ok 'must-pass.yml sets persist-credentials: false'
  else
    fail 'must-pass.yml missing persist-credentials: false'
  fi

  local pat_contents='contents:[[:space:]]+read'
  if grep -Eq "${pat_contents}" "${wf}"; then
    ok 'must-pass.yml declares permissions contents read-only'
  else
    fail 'must-pass.yml missing contents read-only permission'
  fi

  if grep -Eq '(pull_request|pull_request_target)' "${wf}"; then
    fail 'must-pass.yml contains forbidden pull_request trigger'
  else
    ok 'must-pass.yml has zero pull_request triggers'
  fi

  local pat_needs='(^|[[:space:]])needs:'
  if grep -Eq "${pat_needs}" "${wf}"; then
    fail 'must-pass.yml contains forbidden needs:'
  else
    ok 'must-pass.yml has zero needs:'
  fi

  if grep -Fq 'secrets.' "${wf}"; then
    fail 'must-pass.yml contains forbidden secrets reference'
  else
    ok 'must-pass.yml has zero secrets references'
  fi

  if grep -Eq 'continue-on-error' "${wf}"; then
    fail 'must-pass.yml contains forbidden continue-on-error'
  else
    ok 'must-pass.yml has zero continue-on-error'
  fi
}

assert_rc() {
  local want="$1"
  local got="$2"
  local label="$3"
  if [[ "${got}" -eq "${want}" ]]; then
    ok "${label} (rc=${got})"
  else
    fail "${label}: expected rc=${want}, got rc=${got}"
  fi
}

check_stub_cargo_runners() {
  local admit_p="$1"
  local render_p="$2"
  local owners_p="$3"
  local stub_dir=''
  local stub_bin=''
  local nocargo_dir=''
  local stub_cargo=''
  local bash_path=''
  local rc=0

  TMP_DIR="${TMP_DIR:-$(mktemp -d)}"
  stub_dir="${TMP_DIR}/stub-cargo"
  stub_bin="${stub_dir}/bin"
  nocargo_dir="${stub_dir}/nocargo"
  stub_cargo="${stub_bin}/cargo"
  mkdir -p "${stub_bin}" "${nocargo_dir}"

  bash_path="$(command -v bash)"
  ln -sfn "${bash_path}" "${nocargo_dir}/bash"

  printf '%s\n' \
    '#!/usr/bin/env bash' \
    'sub="${1:-}"' \
    'arg2="${2:-}"' \
    'case "${sub}" in' \
    '  check) return_code="${STUB_CHECK_RC:-0}" ;;' \
    '  nextest)' \
    '    if [[ "${arg2}" == "--version" ]]; then return_code="${STUB_NEXTEST_VER_RC:-0}"; else return_code="${STUB_NEXTEST_RC:-0}"; fi ;;' \
    '  clippy)' \
    '    if [[ "${arg2}" == "--version" ]]; then return_code="${STUB_CLIPPY_VER_RC:-0}"; else return_code="${STUB_CLIPPY_RC:-0}"; fi ;;' \
    '  fmt)' \
    '    if [[ "${arg2}" == "--version" ]]; then return_code="${STUB_FMT_VER_RC:-0}"; else return_code="${STUB_FMT_RC:-0}"; fi ;;' \
    '  *) return_code=99 ;;' \
    'esac' \
    'exit "${return_code}"' >"${stub_cargo}"
  chmod +x "${stub_cargo}"

  # run-build.sh exit mappings
  rc=0
  if PATH="${stub_bin}:${PATH}" STUB_CHECK_RC=0 bash .gates/run-build.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 0 "${rc}" 'stub run-build.sh check=0 -> 0'

  rc=0
  if PATH="${stub_bin}:${PATH}" STUB_CHECK_RC=101 bash .gates/run-build.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 1 "${rc}" 'stub run-build.sh check=101 -> 1'

  rc=0
  if PATH="${stub_bin}:${PATH}" STUB_CHECK_RC=3 bash .gates/run-build.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 2 "${rc}" 'stub run-build.sh check=3 -> 2'

  rc=0
  if PATH="${nocargo_dir}" "${bash_path}" .gates/run-build.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 2 "${rc}" 'stub run-build.sh missing cargo -> 2'

  # run-test.sh exit mappings
  rc=0
  if PATH="${stub_bin}:${PATH}" STUB_NEXTEST_RC=0 bash .gates/run-test.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 0 "${rc}" 'stub run-test.sh nextest=0 -> 0'

  rc=0
  if PATH="${stub_bin}:${PATH}" STUB_NEXTEST_RC=100 bash .gates/run-test.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 1 "${rc}" 'stub run-test.sh nextest=100 -> 1'

  rc=0
  if PATH="${stub_bin}:${PATH}" STUB_NEXTEST_RC=101 bash .gates/run-test.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 1 "${rc}" 'stub run-test.sh nextest=101 -> 1'

  rc=0
  if PATH="${stub_bin}:${PATH}" STUB_NEXTEST_RC=3 bash .gates/run-test.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 2 "${rc}" 'stub run-test.sh nextest=3 -> 2'

  rc=0
  if PATH="${stub_bin}:${PATH}" STUB_NEXTEST_VER_RC=1 bash .gates/run-test.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 2 "${rc}" 'stub run-test.sh missing nextest -> 2'

  # run-lint.sh exit mappings
  rc=0
  if PATH="${stub_bin}:${PATH}" STUB_CLIPPY_RC=101 bash .gates/run-lint.sh --admit "${stub_dir}/missing-admit.sh" --render "${stub_dir}/missing-render.sh" --owners "${owners_p}" >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 1 "${rc}" 'stub run-lint.sh clippy=101 -> 1'

  rc=0
  if PATH="${stub_bin}:${PATH}" STUB_CLIPPY_RC=0 STUB_FMT_RC=1 bash .gates/run-lint.sh --admit "${stub_dir}/missing-admit.sh" --render "${stub_dir}/missing-render.sh" --owners "${owners_p}" >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 1 "${rc}" 'stub run-lint.sh fmt=1 -> 1'

  rc=0
  if PATH="${stub_bin}:${PATH}" STUB_CLIPPY_RC=0 STUB_FMT_RC=0 bash .gates/run-lint.sh --admit "${stub_dir}/missing-admit.sh" --render "${stub_dir}/missing-render.sh" --owners "${owners_p}" >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 2 "${rc}" 'stub run-lint.sh missing admit-static.sh -> 2'

  if [[ -n "${admit_p}" ]]; then
    rc=0
    if PATH="${stub_bin}:${PATH}" STUB_CLIPPY_RC=0 STUB_FMT_RC=0 bash .gates/run-lint.sh --admit "${admit_p}" --render "${stub_dir}/missing-render.sh" --owners "${stub_dir}/missing-owners.txt" >/dev/null 2>&1; then rc=0; else rc=$?; fi
    assert_rc 2 "${rc}" 'stub run-lint.sh missing owners roster -> 2'

    rc=0
    if PATH="${stub_bin}:${PATH}" STUB_CLIPPY_RC=0 STUB_FMT_RC=0 bash .gates/run-lint.sh --admit "${admit_p}" --render "${stub_dir}/missing-render.sh" --owners "${owners_p}" >/dev/null 2>&1; then rc=0; else rc=$?; fi
    assert_rc 2 "${rc}" 'stub run-lint.sh missing gate-render.sh -> 2'
  fi

  if [[ -n "${admit_p}" && -n "${render_p}" ]]; then
    rc=0
    if PATH="${stub_bin}:${PATH}" STUB_CLIPPY_RC=0 STUB_FMT_RC=0 bash .gates/run-lint.sh --admit "${admit_p}" --render "${render_p}" --owners "${owners_p}" >/dev/null 2>&1; then rc=0; else rc=$?; fi
    assert_rc 0 "${rc}" 'stub run-lint.sh all-clean with real admit+render+owners -> 0'
  fi
}

check_stub_falsifiers() {
  local admit_p="$1"
  local render_p="$2"
  local owners_p="$3"
  local fstub_bin=''
  local fstub_cargo=''
  local rc=0

  TMP_DIR="${TMP_DIR:-$(mktemp -d)}"
  fstub_bin="${TMP_DIR}/stub-falsifier-bin"
  fstub_cargo="${fstub_bin}/cargo"
  mkdir -p "${fstub_bin}"

  cat >"${fstub_cargo}" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
sub="${1:-}"
arg2="${2:-}"
if [[ "${arg2}" == '--version' ]]; then
  exit 0
fi
if [[ "${STUB_ALWAYS_PASS:-0}" -eq 1 ]]; then
  exit 0
fi
if [[ "${STUB_CONTROL_FAIL:-0}" -eq 1 ]]; then
  exit 101
fi
mpath=''
prev=''
for a in "$@"; do
  if [[ "${prev}" == '--manifest-path' ]]; then
    mpath="${a}"
    break
  fi
  prev="${a}"
done
root="${mpath%/Cargo.toml}"
lib_rs="${root}/src/lib.rs"
case "${sub}" in
  check)
    if grep -Fq '__gate_flow_falsifier_syntax_error' "${lib_rs}"; then exit 101; fi
    exit 0
    ;;
  nextest)
    if grep -Fq '__gate_flow_falsifier_must_fail' "${lib_rs}"; then exit 100; fi
    exit 0
    ;;
  clippy)
    if grep -Fq '__gate_flow_falsifier_clippy_warning' "${lib_rs}"; then exit 101; fi
    exit 0
    ;;
  fmt)
    exit 0
    ;;
  *)
    exit 99
    ;;
esac
EOF
  chmod +x "${fstub_cargo}"

  # falsify-build.sh end-to-end: positive + vacuous-gate negative + broken-control negative
  rc=0
  if PATH="${fstub_bin}:${PATH}" bash .gates/falsify-build.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 0 "${rc}" 'stub falsify-build.sh end-to-end (control=0, mutant=1 -> 0)'

  rc=0
  if PATH="${fstub_bin}:${PATH}" STUB_ALWAYS_PASS=1 bash .gates/falsify-build.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 1 "${rc}" 'stub falsify-build.sh rejects vacuous always-pass gate -> 1'

  rc=0
  if PATH="${fstub_bin}:${PATH}" STUB_CONTROL_FAIL=1 bash .gates/falsify-build.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 1 "${rc}" 'stub falsify-build.sh rejects failing unmutated control -> 1'

  # falsify-test.sh end-to-end: positive + vacuous-gate negative + broken-control negative
  rc=0
  if PATH="${fstub_bin}:${PATH}" bash .gates/falsify-test.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 0 "${rc}" 'stub falsify-test.sh end-to-end (control=0, mutant=1 -> 0)'

  rc=0
  if PATH="${fstub_bin}:${PATH}" STUB_ALWAYS_PASS=1 bash .gates/falsify-test.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 1 "${rc}" 'stub falsify-test.sh rejects vacuous always-pass gate -> 1'

  rc=0
  if PATH="${fstub_bin}:${PATH}" STUB_CONTROL_FAIL=1 bash .gates/falsify-test.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
  assert_rc 1 "${rc}" 'stub falsify-test.sh rejects failing unmutated control -> 1'

  # falsify-lint.sh end-to-end (when external admit+render tools are available)
  if [[ -n "${admit_p}" && -n "${render_p}" ]]; then
    rc=0
    if PATH="${fstub_bin}:${PATH}" ADMIT_BIN="${admit_p}" RENDER_BIN="${render_p}" OWNERS_FILE="${owners_p}" bash .gates/falsify-lint.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
    assert_rc 0 "${rc}" 'stub falsify-lint.sh end-to-end (control=0, mutant=1 -> 0)'

    rc=0
    if PATH="${fstub_bin}:${PATH}" ADMIT_BIN="${admit_p}" RENDER_BIN="${render_p}" OWNERS_FILE="${owners_p}" STUB_ALWAYS_PASS=1 bash .gates/falsify-lint.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
    assert_rc 1 "${rc}" 'stub falsify-lint.sh rejects vacuous always-pass gate -> 1'

    rc=0
    if PATH="${fstub_bin}:${PATH}" ADMIT_BIN="${admit_p}" RENDER_BIN="${render_p}" OWNERS_FILE="${owners_p}" STUB_CONTROL_FAIL=1 bash .gates/falsify-lint.sh >/dev/null 2>&1; then rc=0; else rc=$?; fi
    assert_rc 1 "${rc}" 'stub falsify-lint.sh rejects failing unmutated control -> 1'
  fi
}

check_admit_tool() {
  local admit="$1"
  local out_file=''
  local gid=''

  TMP_DIR="${TMP_DIR:-$(mktemp -d)}"
  out_file="${TMP_DIR}/admit.out"

  if bash "${admit}" --manifest "${MANIFEST}" --owners "${OWNERS}" --scripts-dir '.' >"${out_file}" 2>&1; then
    ok "admit-static.sh exited 0 on ${MANIFEST}"
  else
    fail "admit-static.sh failed on ${MANIFEST}"
    cat "${out_file}" >&2
    return 1
  fi

  for gid in build test lint file-health; do
    if grep -Eq "^ADMIT ${gid} PASS stage=1 " "${out_file}"; then
      ok "admit-static.sh admitted gate ${gid}"
    else
      fail "admit-static.sh missing PASS line for gate ${gid}"
    fi
  done
}

check_render_tool() {
  local render="$1"
  local drifted=''
  local rc=0

  if bash "${render}" --manifest "${MANIFEST}" --out-must "${WORKFLOW}" --check >/dev/null 2>&1; then
    ok 'gate-render.sh --check exited 0 (byte-identical)'
  else
    fail 'gate-render.sh --check failed on must-pass.yml'
    return 1
  fi

  TMP_DIR="${TMP_DIR:-$(mktemp -d)}"
  drifted="${TMP_DIR}/must-pass-drifted.yml"
  cp "${WORKFLOW}" "${drifted}"
  printf ' ' >>"${drifted}"

  rc=0
  if bash "${render}" --manifest "${MANIFEST}" --out-must "${drifted}" --check >/dev/null 2>&1; then
    rc=0
  else
    rc=$?
  fi
  if [[ "${rc}" -ne 0 ]]; then
    ok 'gate-render.sh --check rejected 1-byte drift in must-pass.yml'
  else
    fail 'gate-render.sh --check accepted 1-byte drift in must-pass.yml'
  fi
}

check_wrapper_end_to_end() {
  local e2e_root=''
  local e2e_repo=''
  local e2e_runner=''
  local out_pass=''
  local out_fail=''
  local base_sha=''
  local head_pass=''
  local head_fail=''
  local vline=''

  TMP_DIR="${TMP_DIR:-$(mktemp -d)}"
  e2e_root="${TMP_DIR}/wrapper-e2e"
  e2e_repo="${e2e_root}/repo"
  e2e_runner="${e2e_root}/sandbox-runner.sh"
  out_pass="${e2e_root}/verdict-pass.txt"
  out_fail="${e2e_root}/verdict-fail.txt"

  mkdir -p "${e2e_repo}/.gates" "${e2e_repo}/src"
  cp .gates/gates.yaml "${e2e_repo}/.gates/gates.yaml"
  cp .gates/run-file-health.sh "${e2e_repo}/.gates/run-file-health.sh"
  chmod +x "${e2e_repo}/.gates/run-file-health.sh"

  cat >"${e2e_runner}" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
work_dir=''
budget='30'
ran_file=''
while [[ "$#" -gt 0 ]]; do
  case "$1" in
    --work-dir) work_dir="$2"; shift 2 ;;
    --budget) budget="$2"; shift 2 ;;
    --ran-file) ran_file="$2"; shift 2 ;;
    --gate | --shard | --scope | --head-copies) shift 2 ;;
    --) shift; break ;;
    *) shift ;;
  esac
done
cmd="$1"
printf '1\n' >"${ran_file}"
cd "${work_dir}" || exit 2
read -r -a cmd_argv <<<"${cmd}"
if timeout "${budget}" "${cmd_argv[@]}"; then
  exit 0
else
  exit $?
fi
EOF
  chmod +x "${e2e_runner}"

  git init --quiet "${e2e_repo}"
  git -C "${e2e_repo}" config user.name 'e2e-test'
  git -C "${e2e_repo}" config user.email 'e2e-test@local'

  printf 'const BASE_OK: u32 = 1;\n' >"${e2e_repo}/src/lib.rs"
  git -C "${e2e_repo}" add .
  git -C "${e2e_repo}" -c core.hooksPath=/dev/null commit --quiet -m 'base'
  base_sha="$(git -C "${e2e_repo}" rev-parse HEAD)"

  git -C "${e2e_repo}" checkout --quiet -b pr-pass "${base_sha}"
  printf 'const PASS_OK: u32 = 2;\n' >"${e2e_repo}/src/lib.rs"
  git -C "${e2e_repo}" add src/lib.rs
  git -C "${e2e_repo}" -c core.hooksPath=/dev/null commit --quiet -m 'clean change'
  head_pass="$(git -C "${e2e_repo}" rev-parse HEAD)"

  git -C "${e2e_repo}" checkout --quiet -b pr-defect "${base_sha}"
  : >"${e2e_repo}/src/empty_defect.rs"
  git -C "${e2e_repo}" add src/empty_defect.rs
  git -C "${e2e_repo}" -c core.hooksPath=/dev/null commit --quiet -m 'planted empty-file defect'
  head_fail="$(git -C "${e2e_repo}" rev-parse HEAD)"

  GATE_BASE="${base_sha}" GATE_HEAD="${head_pass}" GATE_SCOPE=auto \
    bash .gates/gate-wrapper.sh \
      --gate file-health --shard 1/1 --budget 30 --out "${out_pass}" \
      --repo "${e2e_repo}" --manifest .gates/gates.yaml --sandbox-runner "${e2e_runner}"
  vline="$(cat "${out_pass}")"
  if [[ "${vline}" == 'GATE file-health PASS ok '* ]]; then
    ok 'gate-wrapper.sh emitted GATE file-health PASS ok on clean tree'
  else
    fail "gate-wrapper.sh clean verdict mismatch: ${vline}"
  fi

  GATE_BASE="${base_sha}" GATE_HEAD="${head_fail}" GATE_SCOPE=auto \
    bash .gates/gate-wrapper.sh \
      --gate file-health --shard 1/1 --budget 30 --out "${out_fail}" \
      --repo "${e2e_repo}" --manifest .gates/gates.yaml --sandbox-runner "${e2e_runner}"
  vline="$(cat "${out_fail}")"
  if [[ "${vline}" == 'GATE file-health FAIL defect '* ]]; then
    ok 'gate-wrapper.sh emitted GATE file-health FAIL defect on planted defect'
  else
    fail "gate-wrapper.sh defect verdict mismatch: ${vline}"
  fi
}

run_self_test() {
  local st_dir=''
  local st_fail=0
  local st_rc=0
  local saved_pass="${PASS_COUNT}"
  local saved_fail="${FAIL_COUNT}"

  st_dir="$(mktemp -d)"
  TMP_DIR="${st_dir}"

  printf 'name: bad\non:\n  pull_request:\njobs:\n  a:\n    needs: b\n' >"${st_dir}/bad.yml"
  PASS_COUNT=0
  FAIL_COUNT=0
  check_workflow "${st_dir}/bad.yml" >/dev/null 2>&1
  if [[ "${FAIL_COUNT}" -lt 2 ]]; then
    printf 'forjar-manifest-test.sh self-test FAIL: bad workflow did not trigger failures\n' >&2
    st_fail=1
  fi

  printf '#!/usr/bin/env bash\necho ok\n' >"${st_dir}/bad-falsifier.sh"
  chmod +x "${st_dir}/bad-falsifier.sh"
  PASS_COUNT=0
  FAIL_COUNT=0
  if check_falsifier_file "${st_dir}/bad-falsifier.sh" >/dev/null 2>&1; then
    printf 'forjar-manifest-test.sh self-test FAIL: falsifier without # mutation: passed\n' >&2
    st_fail=1
  fi

  # Verify fail-closed behavior when external tools are missing without --skip-external-tools
  st_rc=0
  if bash "$0" --admit "${st_dir}/no-admit.sh" --render "${st_dir}/no-render.sh" >/dev/null 2>&1; then
    st_rc=0
  else
    st_rc=$?
  fi
  if [[ "${st_rc}" -ne 2 ]]; then
    printf 'forjar-manifest-test.sh self-test FAIL: missing external tools returned %s (expected 2)\n' "${st_rc}" >&2
    st_fail=1
  fi

  PASS_COUNT="${saved_pass}"
  FAIL_COUNT="${saved_fail}"
  rm -rf "${st_dir:?}"
  TMP_DIR=''

  if [[ "${st_fail}" -ne 0 ]]; then
    return 1
  fi
  printf 'forjar-manifest-test.sh self-test PASS\n'
  return 0
}

main() {
  while [[ "$#" -gt 0 ]]; do
    case "$1" in
      --admit)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 2
        fi
        ADMIT_BIN="$2"
        shift 2
        ;;
      --render)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 2
        fi
        RENDER_BIN="$2"
        shift 2
        ;;
      --owners)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 2
        fi
        OWNERS="$2"
        shift 2
        ;;
      --skip-external-tools)
        SKIP_EXTERNAL_TOOLS=1
        shift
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

  if [[ -z "${ADMIT_BIN}" && -r '.gates/admit-static.sh' ]]; then
    ADMIT_BIN='.gates/admit-static.sh'
  fi
  if [[ -z "${RENDER_BIN}" && -r '.gates/gate-render.sh' ]]; then
    RENDER_BIN='.gates/gate-render.sh'
  fi

  if [[ "${SKIP_EXTERNAL_TOOLS}" -eq 0 ]]; then
    if [[ -z "${ADMIT_BIN}" || ! -r "${ADMIT_BIN}" ]]; then
      printf 'forjar-manifest-test.sh: setup error: admit-static.sh missing or unreadable (pass --admit <path> or --skip-external-tools)\n' >&2
      exit 2
    fi
    if [[ -z "${RENDER_BIN}" || ! -r "${RENDER_BIN}" ]]; then
      printf 'forjar-manifest-test.sh: setup error: gate-render.sh missing or unreadable (pass --render <path> or --skip-external-tools)\n' >&2
      exit 2
    fi
  fi

  check_manifest "${MANIFEST}" "${OWNERS}"

  check_falsifier_file '.gates/falsify-build.sh'
  check_falsifier_file '.gates/falsify-test.sh'
  check_falsifier_file '.gates/falsify-lint.sh'
  check_falsifier_file '.gates/falsify-file-health.sh'

  if bash .gates/run-build.sh --self-test >/dev/null 2>&1; then
    ok 'run-build.sh --self-test passed'
  else
    fail 'run-build.sh --self-test failed'
  fi

  if bash .gates/run-test.sh --self-test >/dev/null 2>&1; then
    ok 'run-test.sh --self-test passed'
  else
    fail 'run-test.sh --self-test failed'
  fi

  if bash .gates/run-lint.sh --self-test >/dev/null 2>&1; then
    ok 'run-lint.sh --self-test passed'
  else
    fail 'run-lint.sh --self-test failed'
  fi

  if bash .gates/run-file-health.sh --self-test >/dev/null 2>&1; then
    ok 'run-file-health.sh --self-test passed'
  else
    fail 'run-file-health.sh --self-test failed'
  fi

  if bash .gates/falsify-file-health.sh --self-test >/dev/null 2>&1; then
    ok 'falsify-file-health.sh --self-test killed mutant'
  else
    fail 'falsify-file-health.sh --self-test failed'
  fi

  if bash .gates/run-file-health.sh >/dev/null 2>&1; then
    ok 'run-file-health.sh passed on real src/ tree'
  else
    fail 'run-file-health.sh failed on real src/ tree'
  fi

  if [[ -n "${RENDER_BIN}" && -r "${RENDER_BIN}" ]]; then
    TMP_DIR="${TMP_DIR:-$(mktemp -d)}"
    WORKFLOW="${TMP_DIR}/must-pass.yml"
    if ! bash "${RENDER_BIN}" --manifest "${MANIFEST}" --out-must "${WORKFLOW}" >/dev/null 2>&1; then
      fail 'gate-render.sh could not render the manifest'
    fi
    check_workflow "${WORKFLOW}"
  fi

  check_stub_cargo_runners "${ADMIT_BIN}" "${RENDER_BIN}" "${OWNERS}"
  check_stub_falsifiers "${ADMIT_BIN}" "${RENDER_BIN}" "${OWNERS}"

  if [[ "${SKIP_EXTERNAL_TOOLS}" -eq 0 ]]; then
    check_admit_tool "${ADMIT_BIN}"
    check_render_tool "${RENDER_BIN}"
    if bash .gates/gate-wrapper.sh --self-test >/dev/null 2>&1; then
      ok 'gate-wrapper.sh --self-test passed (verifies bundled gate-run.sh)'
    else
      fail 'gate-wrapper.sh --self-test failed'
    fi
    check_wrapper_end_to_end
    if bash .gates/gate-edit.sh --self-test >/dev/null 2>&1; then
      ok 'gate-edit.sh --self-test passed'
    else
      fail 'gate-edit.sh --self-test failed'
    fi

    local gr_dir=''
    local gr_changed=''
    local gr_facts=''
    local gr_out=''
    local gr_gid=''
    local gr_pwd=''
    gr_pwd="$(pwd)"
    gr_dir="$(mktemp -d)"
    gr_changed="${gr_dir}/changed.txt"
    gr_facts="${gr_dir}/facts.txt"
    gr_out="${gr_dir}/out.txt"
    printf 'src/main.rs\n' >"${gr_changed}"
    printf 'manifest=%s\nchanged=%s\nprobe=ok\nphase=run\nexit=0\n' "${gr_pwd}/${MANIFEST}" "${gr_changed}" >"${gr_facts}"
    for gr_gid in build test lint file-health; do
      if ! sh .gates/gate-run.sh "${gr_gid}" "${gr_facts}" >"${gr_out}" 2>&1; then
        :
      fi
      if grep -Eq "^GATE ${gr_gid} PASS ok " "${gr_out}"; then
        ok "gate-run.sh accepts real .gates/gates.yaml for ${gr_gid} (PASS ok)"
      else
        fail "gate-run.sh refused real .gates/gates.yaml for ${gr_gid}"
      fi
    done

    printf 'crates/forjar-agent/src/lib.rs\n' >"${gr_changed}"
    for gr_gid in build test lint; do
      if ! sh .gates/gate-run.sh "${gr_gid}" "${gr_facts}" >"${gr_out}" 2>&1; then
        :
      fi
      if grep -Eq "^GATE ${gr_gid} PASS ok " "${gr_out}"; then
        ok "gate-run.sh runs ${gr_gid} on crates-only diff (PASS ok)"
      else
        fail "gate-run.sh did not run ${gr_gid} on crates-only diff"
      fi
    done
    if ! sh .gates/gate-run.sh file-health "${gr_facts}" >"${gr_out}" 2>&1; then
      :
    fi
    if grep -Eq '^GATE file-health PASS na ' "${gr_out}"; then
      ok 'gate-run.sh marks file-health PASS na on crates-only diff'
    else
      fail 'gate-run.sh did not mark file-health PASS na on crates-only diff'
    fi
    rm -rf "${gr_dir:?}"
  fi

  printf 'SUMMARY: %s passed, %s failed\n' "${PASS_COUNT}" "${FAIL_COUNT}"
  if [[ "${FAIL_COUNT}" -ne 0 ]]; then
    exit 1
  fi
  exit 0
}

main "$@"
