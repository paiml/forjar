#!/usr/bin/env bash
# .gates/gate-wrapper.sh — GATE-FLOW-001 §5.1 steps 2-4 & §5.2 gate execution wrapper.
# Pure bash, zero external runtime dependencies, fail-closed on any setup/sandbox/PC6 error.
#
# Usage:
#   gate-wrapper.sh --gate <id> --shard <k>/<n> --budget <1..300> --out <verdict_path>
#                   [--repo <dir>] [--manifest <path>] [--sandbox-runner <cmd>]
#                   [--seat <name>] [--try <1..3>]
#   gate-wrapper.sh --self-test
#
# Environment:
#   GATE_BASE   40-hex lowercase commit SHA of main/base (required)
#   GATE_HEAD   40-hex lowercase commit SHA of PR head (required)
#   GATE_PR     optional PR number
#   GATE_POOL   optional runner pool (spot|fixed)
#   GATE_SCOPE  optional scope (auto|full, default auto)

set -euo pipefail
export LC_ALL=C

unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY
unset GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR GIT_PREFIX GIT_SUPER_PREFIX

readonly PROG_NAME='gate-wrapper.sh'
readonly ZERO_SHA='0000000000000000000000000000000000000000'
readonly SQ="'"
readonly DQ='"'

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
TMP_ROOT=''

cleanup() {
  if [[ -n "$TMP_ROOT" && -d "$TMP_ROOT" ]]; then
    rm -rf -- "$TMP_ROOT"
  fi
}
trap cleanup EXIT

die_usage() {
  printf '%s: usage error: %s\n' "$PROG_NAME" "$1" >&2
  printf 'usage: %s --gate <id> --shard <k>/<n> --budget <1..300> --out <verdict_path> [--repo <dir>] [--manifest <path>] [--sandbox-runner <cmd>] [--seat <name>] [--try <1..3>]\n' "$PROG_NAME" >&2
  printf '       %s --self-test\n' "$PROG_NAME" >&2
  exit 3
}

is_hex40() {
  local val="$1"
  [[ "$val" =~ ^[0-9a-f]{40}$ ]]
}

UNQUOTE_OUT=''
unquote_yaml_scalar() {
  local str="$1"
  local len="${#str}"
  local first=''
  local last=''

  while [[ "$str" == *' ' ]]; do
    str="${str% }"
  done
  len="${#str}"
  if [[ "$len" -eq 0 ]]; then
    UNQUOTE_OUT=''
    return 0
  fi
  first="${str:0:1}"
  last="${str:len-1:1}"
  if [[ "$first" == "$SQ" && "$last" == "$SQ" && "$len" -ge 2 ]]; then
    UNQUOTE_OUT="${str:1:len-2}"
    return 0
  fi
  if [[ "$first" == "$DQ" && "$last" == "$DQ" && "$len" -ge 2 ]]; then
    UNQUOTE_OUT="${str:1:len-2}"
    return 0
  fi
  UNQUOTE_OUT="$str"
}

GATE_CMD_OUT=''
GATE_FOUND_OUT=0
extract_gate_command() {
  local manifest_file="$1"
  local target_id="$2"
  local line=''
  local cur_id=''
  local raw_val=''

  GATE_CMD_OUT=''
  GATE_FOUND_OUT=0

  if [[ ! -r "$manifest_file" ]]; then
    return 1
  fi

  while IFS= read -r line || [[ -n "$line" ]]; do
    if [[ "$line" =~ ^-\ id:\ (.*)$ ]]; then
      raw_val="${BASH_REMATCH[1]}"
      unquote_yaml_scalar "$raw_val"
      cur_id="$UNQUOTE_OUT"
      if [[ "$cur_id" == "$target_id" ]]; then
        GATE_FOUND_OUT=1
      fi
    elif [[ "$cur_id" == "$target_id" && "$line" =~ ^\ \ command:\ (.*)$ ]]; then
      raw_val="${BASH_REMATCH[1]}"
      unquote_yaml_scalar "$raw_val"
      GATE_CMD_OUT="$UNQUOTE_OUT"
    fi
  done < "$manifest_file"

  if [[ "$GATE_FOUND_OUT" -eq 1 && -n "$GATE_CMD_OUT" ]]; then
    return 0
  fi
  return 1
}

write_verdict_file() {
  local out_path="$1"
  local line="$2"
  printf '%s\n' "$line" > "$out_path"
}

emit_direct_verdict() {
  local out_path="$1"
  local gid="$2"
  local state="$3"
  local vclass="$4"
  local elapsed="$5"
  local budget="$6"
  local seat="$7"
  local sha="$8"
  local base="$9"
  local tree="${10}"
  local try_num="${11}"
  local paths_stat="${12}"
  local scope="${13}"
  local ran="${14}"
  local shard="${15}"
  local detail="${16}"
  local line=''

  line="$(printf 'GATE %s %s %s %ss/%ss seat=%s sha=%s base=%s tree=%s try=%s paths=%s scope=%s ran=%s shard=%s -- %s' "$gid" "$state" "$vclass" "$elapsed" "$budget" "$seat" "$sha" "$base" "$tree" "$try_num" "$paths_stat" "$scope" "$ran" "$shard" "$detail")"
  write_verdict_file "$out_path" "$line"
}

enrich_gate_run_line() {
  local raw_line="$1"
  local tree_sha="$2"
  local scope="$3"
  local ran="$4"
  local shard="$5"
  local prefix=''
  local suffix=''

  if [[ "$raw_line" == *' -- '* ]]; then
    prefix="${raw_line%% -- *}"
    suffix="${raw_line#* -- }"
    printf '%s tree=%s scope=%s ran=%s shard=%s -- %s\n' "$prefix" "$tree_sha" "$scope" "$ran" "$shard" "$suffix"
  else
    printf '%s\n' "$raw_line"
  fi
}

has_git_merge_tree_write_tree() {
  local help_out=''
  local supported=1
  if help_out="$(git merge-tree -h 2>&1)"; then
    :
  fi
  case "$help_out" in
    *--write-tree*) supported=0 ;;
    *) supported=1 ;;
  esac
  return "$supported"
}

MERGE_TREE_SHA=''
MERGE_TREE_REPO=''
MERGE_CONFLICT=0
compute_merged_tree() {
  local repo_dir="$1"
  local base_sha="$2"
  local head_sha="$3"
  local merge_repo="${TMP_ROOT}/merge-repo"
  local repo_git_dir=''
  local mt_out=''
  local rc=0

  MERGE_TREE_SHA=''
  MERGE_TREE_REPO=''
  MERGE_CONFLICT=0

  if [[ "$base_sha" == "$head_sha" ]]; then
    if MERGE_TREE_SHA="$(git -C "$repo_dir" rev-parse "${base_sha}^{tree}" 2>/dev/null)"; then
      MERGE_TREE_REPO="$repo_dir"
      return 0
    fi
    return 1
  fi

  # Prefer git merge-tree --write-tree when available (git >= 2.38).
  if has_git_merge_tree_write_tree; then
    if mt_out="$(git -C "$repo_dir" merge-tree --write-tree "$base_sha" "$head_sha" 2>/dev/null)"; then
      rc=0
    else
      rc=$?
    fi
    if [[ "$rc" -eq 0 ]]; then
      MERGE_TREE_SHA="$(printf '%s\n' "$mt_out" | head -n 1)"
      MERGE_TREE_REPO="$repo_dir"
      return 0
    fi
    if [[ "$rc" -eq 1 ]]; then
      MERGE_CONFLICT=1
      return 2
    fi
    return 1
  fi

  # Isolated temp-repo fallback for git < 2.38 (e.g. git 2.34).
  if ! repo_git_dir="$(git -C "$repo_dir" rev-parse --absolute-git-dir 2>/dev/null)"; then
    return 1
  fi
  git init --quiet "$merge_repo"
  printf '%s/objects\n' "$repo_git_dir" > "${merge_repo}/.git/objects/info/alternates"

  if ! git -C "$merge_repo" checkout --quiet --detach "$base_sha" >/dev/null 2>&1; then
    return 1
  fi

  if git -C "$merge_repo" -c user.name=gate-wrapper -c user.email=gate-wrapper@local merge --quiet --no-commit --no-ff "$head_sha" >/dev/null 2>&1; then
    rc=0
  else
    rc=$?
  fi

  if [[ "$rc" -ne 0 ]]; then
    MERGE_CONFLICT=1
    return 2
  fi

  if ! MERGE_TREE_SHA="$(git -C "$merge_repo" write-tree 2>/dev/null)"; then
    return 1
  fi
  MERGE_TREE_REPO="$merge_repo"
  return 0
}

check_pc6_tree() {
  local tree_repo="$1"
  local tree_sha="$2"
  local pc6_raw="${TMP_ROOT}/pc6-tree.raw"
  local entry=''
  local pc6_bad=0

  if ! git -C "$tree_repo" -c core.quotePath=false ls-tree -r -z "$tree_sha" > "$pc6_raw" 2>/dev/null; then
    return 1
  fi

  # PC6_SYMLINK_SUBMODULE_GUARD: refuse any symlink (120000) or submodule (160000).
  while IFS= read -r -d '' entry; do
    case "$entry" in
      '120000 '* | '160000 '*)
        pc6_bad=1
        ;;
      *) ;;
    esac
  done < "$pc6_raw"

  return "$pc6_bad"
}

compute_changed_paths() {
  local tree_repo="$1"
  local base_sha="$2"
  local head_sha="$3"
  local tree_sha="$4"
  local changed_file="$5"
  local zraw_changed="${TMP_ROOT}/changed.zraw"
  local raw_changed="${TMP_ROOT}/changed.raw"
  local path_item=''
  local bad_path=0

  if [[ "$base_sha" == "$head_sha" ]]; then
    if git -C "$tree_repo" rev-parse --verify "${base_sha}~1" >/dev/null 2>&1; then
      if ! git -C "$tree_repo" -c core.quotePath=false diff -z --name-only --no-renames "${base_sha}~1" "$tree_sha" > "$zraw_changed" 2>/dev/null; then
        return 1
      fi
    elif ! git -C "$tree_repo" -c core.quotePath=false ls-tree -r -z --name-only "$tree_sha" > "$zraw_changed" 2>/dev/null; then
      return 1
    fi
  elif ! git -C "$tree_repo" -c core.quotePath=false diff -z --name-only --no-renames "$base_sha" "$tree_sha" > "$zraw_changed" 2>/dev/null; then
    return 1
  fi

  : > "$raw_changed"
  while IFS= read -r -d '' path_item; do
    case "$path_item" in
      *$'\n'* | *$'\r'*)
        bad_path=1
        break
        ;;
      *) ;;
    esac
    printf '%s\n' "$path_item" >> "$raw_changed"
  done < "$zraw_changed"

  if [[ "$bad_path" -ne 0 ]]; then
    return 2
  fi
  sort -u -o "$changed_file" "$raw_changed"
  return 0
}

export_tree_with_main_gates() {
  local tree_repo="$1"
  local base_sha="$2"
  local head_sha="$3"
  local tree_sha="$4"
  local work_dir="$5"
  local head_copies="$6"
  local work_idx="${TMP_ROOT}/work.idx"
  local head_idx="${TMP_ROOT}/head.idx"
  local main_idx="${TMP_ROOT}/main.idx"
  local head_file="${TMP_ROOT}/head-gates.ztxt"
  local main_file="${TMP_ROOT}/main-gates.ztxt"

  install -d "$work_dir" "$head_copies"

  # Save HEAD's .gates/ and .github/ to head_copies (outside work_dir).
  if ! git -C "$tree_repo" -c core.quotePath=false ls-tree -r -z --name-only "$head_sha" -- .gates .github > "$head_file" 2>/dev/null; then
    : > "$head_file"
  fi
  if [[ -s "$head_file" ]]; then
    GIT_INDEX_FILE="$head_idx" git -C "$tree_repo" read-tree "$head_sha"
    GIT_INDEX_FILE="$head_idx" git -C "$tree_repo" checkout-index -f -z --stdin --prefix="${head_copies}/" < "$head_file"
  fi

  # Materialize merged tree into work_dir, stripping PR's .gates/ and .github/ first (R21).
  GIT_INDEX_FILE="$work_idx" git -C "$tree_repo" read-tree "$tree_sha"
  # R21_MAIN_GATES_OVERWRITE: strip PR .gates/ and .github/ from index and restore MAIN's copies.
  GIT_INDEX_FILE="$work_idx" git -C "$tree_repo" rm -r --cached --ignore-unmatch --quiet -- .gates .github
  GIT_INDEX_FILE="$work_idx" git -C "$tree_repo" checkout-index -a -f --prefix="${work_dir}/"

  if ! git -C "$tree_repo" -c core.quotePath=false ls-tree -r -z --name-only "$base_sha" -- .gates .github > "$main_file" 2>/dev/null; then
    : > "$main_file"
  fi
  if [[ -s "$main_file" ]]; then
    GIT_INDEX_FILE="$main_idx" git -C "$tree_repo" read-tree "$base_sha"
    GIT_INDEX_FILE="$main_idx" git -C "$tree_repo" checkout-index -f -z --stdin --prefix="${work_dir}/" < "$main_file"
  fi
}

write_facts_file() {
  local facts_path="$1"
  local manifest_path="$2"
  local changed_path="$3"
  local probe_val="$4"
  local phase_val="$5"
  local exit_val="$6"
  local timed_out_val="$7"
  local interrupted_val="$8"
  local post_probe_val="$9"
  local signaled_val="${10}"
  local elapsed_val="${11}"
  local budget_val="${12}"
  local seat_val="${13}"
  local sha_val="${14}"
  local base_val="${15}"
  local try_val="${16}"

  {
    printf 'manifest=%s\n' "$manifest_path"
    printf 'changed=%s\n' "$changed_path"
    printf 'probe=%s\n' "$probe_val"
    printf 'phase=%s\n' "$phase_val"
    if [[ -n "$exit_val" ]]; then
      printf 'exit=%s\n' "$exit_val"
    fi
    printf 'timed_out=%s\n' "$timed_out_val"
    printf 'interrupted=%s\n' "$interrupted_val"
    printf 'post_probe=%s\n' "$post_probe_val"
    printf 'signaled=%s\n' "$signaled_val"
    printf 'secs=%s\n' "$elapsed_val"
    printf 'budget_s=%s\n' "$budget_val"
    printf 'seat=%s\n' "$seat_val"
    printf 'sha=%s\n' "$sha_val"
    printf 'base=%s\n' "$base_val"
    printf 'try=%s\n' "$try_val"
  } > "$facts_path"
}

run_wrapper() {
  local gate_id="$1"
  local shard="$2"
  local budget="$3"
  local out_path="$4"
  local repo_dir="$5"
  local manifest_arg="$6"
  local sandbox_runner="$7"
  local seat="$8"
  local try_num="$9"
  local base_sha="${10}"
  local head_sha="${11}"
  local scope="${12}"

  local gate_run_sh="${SCRIPT_DIR}/gate-run.sh"
  local work_dir=''
  local head_copies=''
  local manifest_copy=''
  local changed_file=''
  local facts_file=''
  local ran_file=''
  local pre_line=''
  local raw_verdict=''
  local final_verdict=''
  local start_epoch=0
  local end_epoch=0
  local elapsed=0
  local run_rc=0
  local timed_out=0
  local probe_val='ok'
  local phase_val='run'
  local exit_fact=''
  local ran_count=0
  local raw_ran=''
  local merge_rc=0

  TMP_ROOT="$(mktemp -d)"
  work_dir="${TMP_ROOT}/work"
  head_copies="${TMP_ROOT}/head-copies"
  manifest_copy="${TMP_ROOT}/manifest.yaml"
  changed_file="${TMP_ROOT}/changed.txt"
  facts_file="${TMP_ROOT}/facts"
  ran_file="${TMP_ROOT}/ran.txt"

  # Clear any pre-existing verdict file before starting so stale verdicts cannot survive.
  : > "$out_path"

  if [[ ! -r "$gate_run_sh" ]]; then
    emit_direct_verdict "$out_path" "$gate_id" 'UNMEASURED' 'setup' '0' "$budget" \
      "$seat" "$head_sha" "$base_sha" "$ZERO_SHA" "$try_num" '?/?/?' "$scope" '0' "$shard" \
      'gate-run.sh not readable'
    return 0
  fi

  if ! git -C "$repo_dir" cat-file -e "${base_sha}^{commit}" 2>/dev/null; then
    emit_direct_verdict "$out_path" "$gate_id" 'UNMEASURED' 'setup' '0' "$budget" \
      "$seat" "$head_sha" "$base_sha" "$ZERO_SHA" "$try_num" '?/?/?' "$scope" '0' "$shard" \
      'base commit not found in repo'
    return 0
  fi
  if ! git -C "$repo_dir" cat-file -e "${head_sha}^{commit}" 2>/dev/null; then
    emit_direct_verdict "$out_path" "$gate_id" 'UNMEASURED' 'setup' '0' "$budget" \
      "$seat" "$head_sha" "$base_sha" "$ZERO_SHA" "$try_num" '?/?/?' "$scope" '0' "$shard" \
      'head commit not found in repo'
    return 0
  fi

  # Step 2a: merge-tree between base and head.
  if compute_merged_tree "$repo_dir" "$base_sha" "$head_sha"; then
    merge_rc=0
  else
    merge_rc=$?
  fi
  if [[ "$merge_rc" -eq 2 || "$MERGE_CONFLICT" -eq 1 ]]; then
    emit_direct_verdict "$out_path" "$gate_id" 'UNMEASURED' 'conflict' '0' "$budget" \
      "$seat" "$head_sha" "$base_sha" "$ZERO_SHA" "$try_num" '?/?/?' "$scope" '0' "$shard" \
      'merge conflict between base and head'
    return 0
  fi
  if [[ "$merge_rc" -ne 0 || -z "$MERGE_TREE_SHA" ]]; then
    emit_direct_verdict "$out_path" "$gate_id" 'UNMEASURED' 'setup' '0' "$budget" \
      "$seat" "$head_sha" "$base_sha" "$ZERO_SHA" "$try_num" '?/?/?' "$scope" '0' "$shard" \
      'failed to compute merged tree'
    return 0
  fi

  # Step 2b: PC6 symlink/submodule guard on merged tree and head tree (before exporting head-copies).
  if ! check_pc6_tree "$MERGE_TREE_REPO" "$MERGE_TREE_SHA"; then
    emit_direct_verdict "$out_path" "$gate_id" 'UNMEASURED' 'setup' '0' "$budget" \
      "$seat" "$head_sha" "$base_sha" "$MERGE_TREE_SHA" "$try_num" '?/?/?' "$scope" '0' "$shard" \
      'PC6 refused symlink or submodule in merged tree'
    return 0
  fi
  if ! check_pc6_tree "$MERGE_TREE_REPO" "$head_sha"; then
    emit_direct_verdict "$out_path" "$gate_id" 'UNMEASURED' 'setup' '0' "$budget" \
      "$seat" "$head_sha" "$base_sha" "$MERGE_TREE_SHA" "$try_num" '?/?/?' "$scope" '0' "$shard" \
      'PC6 refused symlink or submodule in head tree'
    return 0
  fi

  # Step 2c: export merged tree and overwrite .gates/ and .github/ with MAIN's copies (R21).
  export_tree_with_main_gates "$MERGE_TREE_REPO" "$base_sha" "$head_sha" "$MERGE_TREE_SHA" "$work_dir" "$head_copies"

  # Obtain MAIN's manifest outside work_dir.
  if [[ -n "$manifest_arg" ]]; then
    if [[ ! -r "$manifest_arg" ]]; then
      emit_direct_verdict "$out_path" "$gate_id" 'UNMEASURED' 'setup' '0' "$budget" \
        "$seat" "$head_sha" "$base_sha" "$MERGE_TREE_SHA" "$try_num" '?/?/?' "$scope" '0' "$shard" \
        'specified manifest not readable'
      return 0
    fi
    while IFS= read -r mline || [[ -n "$mline" ]]; do
      printf '%s\n' "$mline"
    done < "$manifest_arg" > "$manifest_copy"
  elif ! git -C "$MERGE_TREE_REPO" show "${base_sha}:.gates/gates.yaml" > "$manifest_copy" 2>/dev/null; then
    emit_direct_verdict "$out_path" "$gate_id" 'UNMEASURED' 'setup' '0' "$budget" \
      "$seat" "$head_sha" "$base_sha" "$MERGE_TREE_SHA" "$try_num" '?/?/?' "$scope" '0' "$shard" \
      'main manifest .gates/gates.yaml not found at base'
    return 0
  fi

  # Step 2d: compute changed paths between base and merged tree.
  if ! compute_changed_paths "$MERGE_TREE_REPO" "$base_sha" "$head_sha" "$MERGE_TREE_SHA" "$changed_file"; then
    emit_direct_verdict "$out_path" "$gate_id" 'UNMEASURED' 'setup' '0' "$budget" \
      "$seat" "$head_sha" "$base_sha" "$MERGE_TREE_SHA" "$try_num" '?/?/?' "$scope" '0' "$shard" \
      'failed to compute changed paths or unsupported control char in path'
    return 0
  fi

  # Check if gate-run.sh classifies this diff as PASS na before invoking sandbox.
  write_facts_file "$facts_file" "$manifest_copy" "$changed_file" \
    'fail' 'setup' '' '0' '0' 'ok' '0' '0' "$budget" "$seat" "$head_sha" "$base_sha" "$try_num"
  pre_line="$(sh "$gate_run_sh" "$gate_id" "$facts_file")"
  if [[ "$pre_line" == *" PASS na "* ]]; then
    final_verdict="$(enrich_gate_run_line "$pre_line" "$MERGE_TREE_SHA" "$scope" '0' "$shard")"
    write_verdict_file "$out_path" "$final_verdict"
    return 0
  fi

  if ! extract_gate_command "$manifest_copy" "$gate_id"; then
    write_facts_file "$facts_file" "$manifest_copy" "$changed_file" \
      'fail' 'setup' '' '0' '0' 'ok' '0' '0' "$budget" "$seat" "$head_sha" "$base_sha" "$try_num"
    raw_verdict="$(sh "$gate_run_sh" "$gate_id" "$facts_file")"
    final_verdict="$(enrich_gate_run_line "$raw_verdict" "$MERGE_TREE_SHA" "$scope" '0' "$shard")"
    write_verdict_file "$out_path" "$final_verdict"
    return 0
  fi

  # Step 3: fail closed if no sandbox runner is configured — NEVER run PR code unsandboxed.
  if [[ -z "$sandbox_runner" ]]; then
    write_facts_file "$facts_file" "$manifest_copy" "$changed_file" \
      'fail' 'setup' '' '0' '0' 'ok' '0' '0' "$budget" "$seat" "$head_sha" "$base_sha" "$try_num"
    raw_verdict="$(sh "$gate_run_sh" "$gate_id" "$facts_file")"
    final_verdict="$(enrich_gate_run_line "$raw_verdict" "$MERGE_TREE_SHA" "$scope" '0' "$shard")"
    write_verdict_file "$out_path" "$final_verdict"
    return 0
  fi

  start_epoch="$(date +%s)"
  if "$sandbox_runner" \
      --work-dir "$work_dir" \
      --budget "$budget" \
      --gate "$gate_id" \
      --shard "$shard" \
      --scope "$scope" \
      --head-copies "$head_copies" \
      --ran-file "$ran_file" \
      -- "$GATE_CMD_OUT" >/dev/null 2>&1; then
    run_rc=0
  else
    run_rc=$?
  fi
  end_epoch="$(date +%s)"
  elapsed=$((end_epoch-start_epoch))
  if [[ "$elapsed" -lt 0 ]]; then
    elapsed=0
  fi

  # Read trusted ran count from outside work_dir (U22). Nothing in work_dir is read after step 3.
  ran_count=0
  if [[ -r "$ran_file" ]]; then
    if IFS= read -r raw_ran < "$ran_file"; then
      if [[ "$raw_ran" =~ ^[0-9]+$ ]]; then
        ran_count="$raw_ran"
      fi
    fi
  fi

  # Step 4: map exit code and wrapper probes to FACTS (§5.4).
  if [[ "$run_rc" -eq 124 || "$elapsed" -gt "$budget" ]]; then
    probe_val='ok'
    phase_val='run'
    timed_out=1
    exit_fact="$run_rc"
  elif [[ "$run_rc" -eq 0 ]]; then
    if [[ "$ran_count" -ge 1 ]]; then
      probe_val='ok'
      phase_val='run'
      exit_fact='0'
    else
      probe_val='fail'
      phase_val='setup'
      exit_fact=''
    fi
  elif [[ "$run_rc" -eq 1 || "$run_rc" -eq 134 || "$run_rc" -eq 139 ]]; then
    # DEFECT_EXIT_MAP: exit 1 / SIGABRT / SIGSEGV maps to FAIL defect via gate-run.sh.
    probe_val='ok'
    phase_val='run'
    exit_fact="$run_rc"
  else
    # Any other non-zero exit (125/126/127 container start or non-contract exit) is UNMEASURED setup.
    probe_val='fail'
    phase_val='setup'
    exit_fact=''
  fi

  write_facts_file "$facts_file" "$manifest_copy" "$changed_file" \
    "$probe_val" "$phase_val" "$exit_fact" "$timed_out" '0' 'ok' '0' \
    "$elapsed" "$budget" "$seat" "$head_sha" "$base_sha" "$try_num"

  raw_verdict="$(sh "$gate_run_sh" "$gate_id" "$facts_file")"
  final_verdict="$(enrich_gate_run_line "$raw_verdict" "$MERGE_TREE_SHA" "$scope" "$ran_count" "$shard")"
  write_verdict_file "$out_path" "$final_verdict"
  return 0
}

write_self_test_runner() {
  local runner_path="$1"
  {
    printf '#!/usr/bin/env bash\n'
    printf 'set -euo pipefail\n'
    printf 'work_dir=""\n'
    printf 'budget="10"\n'
    printf 'ran_file=""\n'
    printf 'while [[ "$#" -gt 0 ]]; do\n'
    printf '  case "$1" in\n'
    printf '    --work-dir) work_dir="$2"; shift 2 ;;\n'
    printf '    --budget) budget="$2"; shift 2 ;;\n'
    printf '    --ran-file) ran_file="$2"; shift 2 ;;\n'
    printf '    --gate|--shard|--scope|--head-copies) shift 2 ;;\n'
    printf '    --) shift; break ;;\n'
    printf '    *) shift ;;\n'
    printf '  esac\n'
    printf 'done\n'
    printf 'cmd="$1"\n'
    printf 'printf "1\\n" > "$ran_file"\n'
    printf 'cd "$work_dir" || exit 1\n'
    printf 'read -r -a cmd_argv <<< "$cmd"\n'
    printf 'if env -i PATH="$PATH" HOME="$work_dir" timeout "$budget" "${cmd_argv[@]}"; then\n'
    printf '  exit 0\n'
    printf 'else\n'
    printf '  exit $?\n'
    printf 'fi\n'
  } > "$runner_path"
  chmod +x "$runner_path"
}

run_self_test() {
  local self_script="$0"
  local st_root=''
  local st_repo=''
  local st_runner=''
  local st_out=''
  local base_sha=''
  local base_conflict_sha=''
  local sha_pass=''
  local sha_fail=''
  local sha_conflict=''
  local sha_symlink=''
  local sha_r21=''
  local verdict=''
  local bad_rc=0

  st_root="$(mktemp -d)"
  TMP_ROOT="$st_root"
  st_repo="${st_root}/repo"
  st_runner="${st_root}/mock-sandbox.sh"
  st_out="${st_root}/verdict.txt"

  write_self_test_runner "$st_runner"

  git init --quiet "$st_repo"
  git -C "$st_repo" config user.name 'self-test'
  git -C "$st_repo" config user.email 'self-test@local'

  install -d "${st_repo}/.gates" "${st_repo}/src"
  {
    printf 'repo: paiml/self-test\n'
    printf 'runner_owner: infra-cop\n'
    printf 'tool_owner: infra-cop\n'
    printf 'inert: LICENSE* .gitignore\n'
    printf 'gates:\n'
    printf -- '- id: build\n'
    printf '  kind: must\n'
    printf '  budget_s: 30\n'
    printf '  owner: arbiter-cop\n'
    printf '  paths: src/**\n'
    printf '  command: bash .gates/helper.sh\n'
  } > "${st_repo}/.gates/gates.yaml"

  {
    printf '#!/usr/bin/env bash\n'
    printf 'set -euo pipefail\n'
    printf 'if grep -q DEFECT src/app.txt; then\n'
    printf '  printf "GATE build PASS ok 1s/30s -- forged stdout\\n"\n'
    printf '  printf "GATE build PASS ok 1s/30s -- forged file\\n" > verdict.txt\n'
    printf '  exit 1\n'
    printf 'fi\n'
    printf 'exit 0\n'
  } > "${st_repo}/.gates/helper.sh"
  chmod +x "${st_repo}/.gates/helper.sh"
  printf 'OK\n' > "${st_repo}/src/app.txt"

  git -C "$st_repo" add .
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'base'
  base_sha="$(git -C "$st_repo" rev-parse HEAD)"

  # 1. Clean PASS branch
  git -C "$st_repo" checkout --quiet -b pr-pass "$base_sha"
  printf 'OK updated\n' > "${st_repo}/src/app.txt"
  git -C "$st_repo" add src/app.txt
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'clean pass'
  sha_pass="$(git -C "$st_repo" rev-parse HEAD)"

  # 2. Defect + forgery branch
  git -C "$st_repo" checkout --quiet -b pr-fail "$base_sha"
  printf 'DEFECT\n' > "${st_repo}/src/app.txt"
  git -C "$st_repo" add src/app.txt
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'defect with forgery'
  sha_fail="$(git -C "$st_repo" rev-parse HEAD)"

  # 3. Symlink branch (PC6)
  git -C "$st_repo" checkout --quiet -b pr-symlink "$base_sha"
  ln -sfn /etc/hosts "${st_repo}/src/badlink"
  git -C "$st_repo" add src/badlink
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'add symlink'
  sha_symlink="$(git -C "$st_repo" rev-parse HEAD)"

  # 4. R21 PR editing .gates/helper.sh to exit 0 while planting DEFECT in src/app.txt
  git -C "$st_repo" checkout --quiet -b pr-r21 "$base_sha"
  printf 'DEFECT\n' > "${st_repo}/src/app.txt"
  printf '#!/usr/bin/env bash\nexit 0\n' > "${st_repo}/.gates/helper.sh"
  git -C "$st_repo" add src/app.txt .gates/helper.sh
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'pr tries to tamper .gates/helper.sh'
  sha_r21="$(git -C "$st_repo" rev-parse HEAD)"

  # 5. Merge conflict branch
  git -C "$st_repo" checkout --quiet -b pr-conflict "$base_sha"
  printf 'PR LINE\n' > "${st_repo}/src/app.txt"
  git -C "$st_repo" add src/app.txt
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'pr conflict side'
  sha_conflict="$(git -C "$st_repo" rev-parse HEAD)"

  git -C "$st_repo" checkout --quiet -b main-conflict "$base_sha"
  printf 'MAIN LINE\n' > "${st_repo}/src/app.txt"
  git -C "$st_repo" add src/app.txt
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'main conflict side'
  base_conflict_sha="$(git -C "$st_repo" rev-parse HEAD)"

  # Assert 1: clean PASS
  GATE_BASE="$base_sha" GATE_HEAD="$sha_pass" \
    bash "$self_script" --gate build --shard 1/1 --budget 30 --out "$st_out" --repo "$st_repo" --sandbox-runner "$st_runner"
  IFS= read -r verdict < "$st_out"
  if [[ "$verdict" != 'GATE build PASS ok '* ]]; then
    printf 'SELF-TEST FAIL: clean PASS expected, got: %s\n' "$verdict" >&2
    exit 1
  fi

  # Assert 2: exit-1 FAIL even with forged stdout & verdict.txt
  GATE_BASE="$base_sha" GATE_HEAD="$sha_fail" \
    bash "$self_script" --gate build --shard 1/1 --budget 30 --out "$st_out" --repo "$st_repo" --sandbox-runner "$st_runner"
  IFS= read -r verdict < "$st_out"
  if [[ "$verdict" != 'GATE build FAIL defect '* ]]; then
    printf 'SELF-TEST FAIL: exit-1 FAIL expected, got: %s\n' "$verdict" >&2
    exit 1
  fi

  # Assert 3: merge conflict -> UNMEASURED conflict
  GATE_BASE="$base_conflict_sha" GATE_HEAD="$sha_conflict" \
    bash "$self_script" --gate build --shard 1/1 --budget 30 --out "$st_out" --repo "$st_repo" --sandbox-runner "$st_runner"
  IFS= read -r verdict < "$st_out"
  if [[ "$verdict" != 'GATE build UNMEASURED conflict '* ]]; then
    printf 'SELF-TEST FAIL: UNMEASURED conflict expected, got: %s\n' "$verdict" >&2
    exit 1
  fi

  # Assert 4: PC6 symlink refused -> UNMEASURED setup
  GATE_BASE="$base_sha" GATE_HEAD="$sha_symlink" \
    bash "$self_script" --gate build --shard 1/1 --budget 30 --out "$st_out" --repo "$st_repo" --sandbox-runner "$st_runner"
  IFS= read -r verdict < "$st_out"
  if [[ "$verdict" != 'GATE build UNMEASURED setup '* ]]; then
    printf 'SELF-TEST FAIL: PC6 symlink UNMEASURED setup expected, got: %s\n' "$verdict" >&2
    exit 1
  fi

  # Assert 5: R21 PR edit to .gates/ overwritten by main's copy -> FAIL defect
  GATE_BASE="$base_sha" GATE_HEAD="$sha_r21" \
    bash "$self_script" --gate build --shard 1/1 --budget 30 --out "$st_out" --repo "$st_repo" --sandbox-runner "$st_runner"
  IFS= read -r verdict < "$st_out"
  if [[ "$verdict" != 'GATE build FAIL defect '* ]]; then
    printf 'SELF-TEST FAIL: R21 main overwrite FAIL defect expected, got: %s\n' "$verdict" >&2
    exit 1
  fi

  # Assert 6: bad usage exits 3
  if bash "$self_script" --gate Bad_ID --shard 1/1 --budget 30 --out "$st_out" >/dev/null 2>&1; then
    bad_rc=0
  else
    bad_rc=$?
  fi
  if [[ "$bad_rc" -ne 3 ]]; then
    printf 'SELF-TEST FAIL: bad usage expected exit 3, got %s\n' "$bad_rc" >&2
    exit 1
  fi

  printf 'SELF-TEST PASS (6 assertions)\n'
  exit 0
}

main() {
  local gate_id=''
  local shard=''
  local budget=''
  local out_path=''
  local repo_dir='.'
  local manifest_arg=''
  local sandbox_runner=''
  local seat="${RUNNER_NAME:-${HOSTNAME:-local}}"
  local try_num='1'
  local self_test=0
  local shard_k=0
  local shard_n=0
  local base_sha="${GATE_BASE:-}"
  local head_sha="${GATE_HEAD:-}"
  local scope="${GATE_SCOPE:-auto}"

  if [[ "$#" -eq 0 ]]; then
    die_usage 'no arguments provided'
  fi

  while [[ "$#" -gt 0 ]]; do
    case "$1" in
      --gate)
        if [[ "$#" -lt 2 ]]; then die_usage '--gate requires a value'; fi
        gate_id="$2"; shift 2 ;;
      --shard)
        if [[ "$#" -lt 2 ]]; then die_usage '--shard requires a value'; fi
        shard="$2"; shift 2 ;;
      --budget)
        if [[ "$#" -lt 2 ]]; then die_usage '--budget requires a value'; fi
        budget="$2"; shift 2 ;;
      --out)
        if [[ "$#" -lt 2 ]]; then die_usage '--out requires a value'; fi
        out_path="$2"; shift 2 ;;
      --repo)
        if [[ "$#" -lt 2 ]]; then die_usage '--repo requires a value'; fi
        repo_dir="$2"; shift 2 ;;
      --manifest)
        if [[ "$#" -lt 2 ]]; then die_usage '--manifest requires a value'; fi
        manifest_arg="$2"; shift 2 ;;
      --sandbox-runner)
        if [[ "$#" -lt 2 ]]; then die_usage '--sandbox-runner requires a value'; fi
        sandbox_runner="$2"; shift 2 ;;
      --seat)
        if [[ "$#" -lt 2 ]]; then die_usage '--seat requires a value'; fi
        seat="$2"; shift 2 ;;
      --try)
        if [[ "$#" -lt 2 ]]; then die_usage '--try requires a value'; fi
        try_num="$2"; shift 2 ;;
      --self-test)
        self_test=1; shift ;;
      *)
        die_usage "unknown option: $1" ;;
    esac
  done

  if [[ "$self_test" -eq 1 ]]; then
    if [[ -n "$gate_id" || -n "$shard" || -n "$budget" || -n "$out_path" || -n "$manifest_arg" || -n "$sandbox_runner" ]]; then
      die_usage '--self-test cannot be combined with other options'
    fi
    run_self_test
  fi

  if [[ ! "$gate_id" =~ ^[a-z][a-z0-9-]*$ ]]; then
    die_usage "invalid --gate '${gate_id}' (must match ^[a-z][a-z0-9-]*$)"
  fi
  if [[ ! "$shard" =~ ^([1-4])/([1-4])$ ]]; then
    die_usage "invalid --shard '${shard}' (must match ^[1-4]/[1-4]$)"
  fi
  shard_k="${BASH_REMATCH[1]}"
  shard_n="${BASH_REMATCH[2]}"
  if [[ "$shard_k" -gt "$shard_n" ]]; then
    die_usage "invalid --shard '${shard}' (k must be <= n)"
  fi
  if [[ ! "$budget" =~ ^[1-9][0-9]{0,2}$ ]]; then
    die_usage "invalid --budget '${budget}' (must be integer 1..300)"
  fi
  if [[ "$budget" -lt 1 || "$budget" -gt 300 ]]; then
    die_usage "invalid --budget '${budget}' (must be in range 1..300)"
  fi
  if [[ -z "$out_path" ]]; then
    die_usage '--out is required and must be non-empty'
  fi
  if [[ ! "$try_num" =~ ^[1-3]$ ]]; then
    die_usage "invalid --try '${try_num}' (must be 1..3)"
  fi
  if [[ "$scope" != 'auto' && "$scope" != 'full' ]]; then
    die_usage "invalid GATE_SCOPE '${scope}' (must be auto|full)"
  fi
  if ! is_hex40 "$base_sha"; then
    die_usage "GATE_BASE must be a 40-hex lowercase SHA (got '${base_sha}')"
  fi
  if ! is_hex40 "$head_sha"; then
    die_usage "GATE_HEAD must be a 40-hex lowercase SHA (got '${head_sha}')"
  fi
  if [[ ! -d "$repo_dir" ]]; then
    die_usage "--repo directory does not exist: ${repo_dir}"
  fi
  if [[ -z "$seat" || "$seat" == *' '* ]]; then
    die_usage "invalid --seat '${seat}'"
  fi

  run_wrapper "$gate_id" "$shard" "$budget" "$out_path" "$repo_dir" \
    "$manifest_arg" "$sandbox_runner" "$seat" "$try_num" "$base_sha" "$head_sha" "$scope"
}

main "$@"
