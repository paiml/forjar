#!/usr/bin/env bash
# The head-bound store receipt check (forjar#876). It is ADDED on top of the
# committed `.quorum/<slug>.json` checks of gates E and R, never instead of
# them: a PR passes only if the committed-file check passes AND this passes.
#
#   dogfood_store_require          fails (UNMEASURED) when QUORUM_STORE is unset
#                                  or empty; call once, before any PR is checked.
#   dogfood_store_check PR HEAD MERGE
#                                  sets DOGFOOD_STORE_TOKEN (ok|missing|waived|
#                                  thin) and DOGFOOD_STORE_WHY. Anything but `ok`
#                                  is a refusal. Never fetches anything.
#
# Step 1 runs the UNCHANGED scripts/quorum-store-gate.sh, read from MERGE^1 (the
# base the PR lands on, never HEAD, so a PR cannot edit its own judge) with its
# allowlist, on `$QUORUM_STORE/quorum/$REPO/<pr>/<headRefOid>.json`; step 2,
# only if step 1 passed, applies the UNCHANGED DOGFOOD_RECEIPT_JQ floors to that
# same file. The test-only overrides the store gate honours are unset here.
# shellcheck source=scripts/dogfood/lib/receipt.sh
. "$(dirname "${BASH_SOURCE[0]}")/receipt.sh"

dogfood_store_require() {
  if [ -z "${QUORUM_STORE:-}" ]; then
    fail "QUORUM_STORE is unset or empty, so the head-bound store receipts cannot be read — UNMEASURED (export QUORUM_STORE; the gate's built-in default is never read)"
  fi
}

declare -gA _DF_STORE_HEAD_OK=()
declare -gA _DF_STORE_PARENT=()
declare -gA _DF_STORE_BASE=()
declare -gA _DF_STORE_JUDGE=()
_DF_STORE_JUDGE_ROOT=""

_dogfood_store_cleanup() {
  # Best-effort and always 0: under the caller's set -e a failing command here
  # would abort this trap before the chained caller handler runs.
  if [ -n "${_DF_STORE_JUDGE_ROOT:-}" ] && [ -d "${_DF_STORE_JUDGE_ROOT}" ]; then
    rm -rf -- "${_DF_STORE_JUDGE_ROOT:?}" 2>/dev/null || true
  fi
  return 0
}

_dogfood_store_ret() {
  return "$1"
}

# Chains onto a caller's EXIT trap instead of replacing it: a library that
# clobbers EXIT breaks whoever sourced it. Unescapes bash's single-quoted
# `trap -p EXIT` output in pure bash so embedded single quotes and multiline
# handlers survive intact, and restores the original `$?` before running the
# caller's handler (using `||` on non-zero so `set -e` does not abort the trap
# before the caller's handler executes).
_dogfood_store_arm_cleanup() {
  local raw prior="" sq="'" esc="'\\''" nl=$'\n'
  raw="$(trap -p EXIT)"
  if [[ "$raw" == "trap -- '"*"' EXIT" ]]; then
    prior="${raw#"trap -- '"}"
    prior="${prior%"' EXIT"}"
    prior="${prior//"$esc"/$sq}"
  fi
  if [ -n "$prior" ]; then
    # shellcheck disable=SC2064,SC2154
    trap "_df_store_rc=\$?; _dogfood_store_cleanup; if [ \"\$_df_store_rc\" -eq 0 ]; then${nl}${prior}${nl}else${nl}_dogfood_store_ret \"\$_df_store_rc\" || {${nl}${prior}${nl}}${nl}fi" EXIT
  else
    trap "_dogfood_store_cleanup" EXIT
  fi
}

dogfood_store_check() {
  local pr="$1" head="$2" merge="$3" parent base jdir out rc=0 file why blob pb_key
  DOGFOOD_STORE_TOKEN=missing
  DOGFOOD_STORE_WHY=""
  if ! [[ "$head" =~ ^[0-9a-f]{40}$ ]]; then
    DOGFOOD_STORE_WHY="headRefOid '${head}' of PR #${pr} is missing, not 40 lowercase hex, or not in this checkout (run: git fetch origin '+refs/pull/*/head:refs/remotes/origin/pr/*')"
    return 0
  fi
  if [ -z "${_DF_STORE_HEAD_OK[$head]+x}" ]; then
    if ! git cat-file -e "${head}^{commit}" 2>/dev/null; then
      DOGFOOD_STORE_WHY="headRefOid '${head}' of PR #${pr} is missing, not 40 lowercase hex, or not in this checkout (run: git fetch origin '+refs/pull/*/head:refs/remotes/origin/pr/*')"
      return 0
    fi
    _DF_STORE_HEAD_OK["$head"]=1
  fi
  if [ -z "${QUORUM_STORE:-}" ]; then
    DOGFOOD_STORE_WHY="QUORUM_STORE is unset or empty (the gate's built-in default is never read)"
    return 0
  fi
  # An empty key is a bad array subscript in bash, which aborts the caller.
  # It is a verdict, not a crash.
  if [ -z "$merge" ]; then
    DOGFOOD_STORE_WHY="PR #${pr} has no merge commit, so the judge cannot be placed on its base"
    return 0
  fi
  if [ -n "${_DF_STORE_PARENT[$merge]+x}" ]; then
    parent="${_DF_STORE_PARENT[$merge]}"
  else
    parent="$(git rev-parse --verify -q "${merge}^1^{commit}" 2>/dev/null)" || {
      DOGFOOD_STORE_WHY="cannot resolve ${merge}^1 for PR #${pr}, so the judge cannot be read from the base"
      return 0
    }
    _DF_STORE_PARENT["$merge"]="$parent"
  fi
  pb_key="${parent}|${head}"
  if [ -n "${_DF_STORE_BASE[$pb_key]+x}" ]; then
    base="${_DF_STORE_BASE[$pb_key]}"
  else
    base="$(git merge-base "$parent" "$head" 2>/dev/null)" || {
      DOGFOOD_STORE_WHY="no merge base between ${merge}^1 and ${head} for PR #${pr}"
      return 0
    }
    _DF_STORE_BASE["$pb_key"]="$base"
  fi
  if [ -n "${_DF_STORE_JUDGE[$parent]+x}" ]; then
    jdir="${_DF_STORE_JUDGE[$parent]}"
  else
    if [ -z "${_DF_STORE_JUDGE_ROOT:-}" ]; then
      _DF_STORE_JUDGE_ROOT="$(mktemp -d)"
      _dogfood_store_arm_cleanup
    fi
    jdir="$(mktemp -d "${_DF_STORE_JUDGE_ROOT%/}/XXXXXX")"
    if ! { git show "${parent}:scripts/quorum-store-gate.sh" >"${jdir:?}/quorum-store-gate.sh" 2>/dev/null \
      && git show "${parent}:scripts/quorum-models.json" >"${jdir:?}/quorum-models.json" 2>/dev/null; }; then
      DOGFOOD_STORE_WHY="scripts/quorum-store-gate.sh or quorum-models.json is not committed at ${merge}^1"
      return 0
    fi
    _DF_STORE_JUDGE["$parent"]="$jdir"
  fi
  out="$(env -u QUORUM_TEST_MODE -u PR_AUTHOR_MODELS QUORUM_REPO="$REPO" QUORUM_STORE="$QUORUM_STORE" \
    PR_NUMBER="$pr" PR_HEAD_SHA="$head" PR_BASE_SHA="$base" bash "${jdir:?}/quorum-store-gate.sh" 2>&1)" || rc=$?
  if [ "$rc" -ne 0 ]; then
    DOGFOOD_STORE_WHY="store gate refused PR #${pr}: ${out}"
    return 0
  fi
  file="$QUORUM_STORE/quorum/$REPO/$pr/$head.json"
  rc=0
  blob="$(dogfood_file_blob "$file")" || rc=$?
  if [ "$rc" -eq 3 ]; then
    DOGFOOD_STORE_WHY="the store receipt $file for PR #${pr} holds a NUL byte, which a shell variable drops: refused"
    DOGFOOD_STORE_TOKEN=thin
    return 0
  elif [ "$rc" -ne 0 ]; then
    DOGFOOD_STORE_WHY="the store receipt $file for PR #${pr} cannot be read"
    return 0
  fi
  why="$(dogfood_receipt_status "$blob" "$head" "$base" "$head" "$merge" HEAD)"
  DOGFOOD_STORE_WHY="$why"
  case "$why" in
    ok) DOGFOOD_STORE_TOKEN=ok ;;
    *waiver*) DOGFOOD_STORE_TOKEN=waived ;;
    *) DOGFOOD_STORE_TOKEN=thin ;;
  esac
  return 0
}
