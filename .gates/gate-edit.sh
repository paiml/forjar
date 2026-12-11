#!/usr/bin/env bash
# .gates/gate-edit.sh — GATE-FLOW-001 §7.2 gate-edit shadow runner.
# Pure bash, zero external runtime dependencies, fail-closed on missing sandbox runner or PC6 violation.
#
# Usage:
#   gate-edit.sh --out <verdict_path> [--repo <dir>] [--manifest <path>] [--sandbox-runner <cmd>]
#   gate-edit.sh --self-test
#
# Environment:
#   GATE_BASE   40-hex lowercase commit SHA of main/base (required)
#   GATE_HEAD   40-hex lowercase commit SHA of PR head (required)
#   GATE_PR     optional PR number
#   GATE_POOL   optional runner pool (spot|fixed)

set -euo pipefail
export LC_ALL=C

unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY
unset GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR GIT_PREFIX GIT_SUPER_PREFIX

readonly PROG_NAME='gate-edit.sh'
readonly SQ="'"
readonly DQ='"'

TMP_ROOT=''

cleanup() {
  if [[ -n "$TMP_ROOT" && -d "$TMP_ROOT" ]]; then
    rm -rf -- "$TMP_ROOT"
  fi
}
trap cleanup EXIT

die_usage() {
  printf '%s: usage error: %s\n' "$PROG_NAME" "$1" >&2
  printf 'usage: %s --out <verdict_path> [--repo <dir>] [--manifest <path>] [--sandbox-runner <cmd>]\n' "$PROG_NAME" >&2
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

  if ! repo_git_dir="$(git -C "$repo_dir" rev-parse --absolute-git-dir 2>/dev/null)"; then
    return 1
  fi
  git init --quiet "$merge_repo"
  printf '%s/objects\n' "$repo_git_dir" > "${merge_repo}/.git/objects/info/alternates"

  if ! git -C "$merge_repo" checkout --quiet --detach "$base_sha" >/dev/null 2>&1; then
    return 1
  fi

  if git -C "$merge_repo" -c user.name=gate-edit -c user.email=gate-edit@local merge --quiet --no-commit --no-ff "$head_sha" >/dev/null 2>&1; then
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

# Parsed HEAD manifest arrays
declare -a HEAD_GATE_ID=()
declare -a HEAD_GATE_BUDGET=()
declare -a HEAD_GATE_CMD=()
declare -a HEAD_GATE_FALSIFIER=()
declare -a HEAD_GATE_BLOCK=()
HEAD_GATE_COUNT=0
HEAD_MANIFEST_INVALID_ID=0

parse_head_manifest() {
  local manifest_file="$1"
  local line=''
  local cur_id=''
  local cur_budget='60'
  local cur_cmd=''
  local cur_falsifier=''
  local cur_block=''
  local in_gate=0
  local raw_val=''

  HEAD_GATE_ID=()
  HEAD_GATE_BUDGET=()
  HEAD_GATE_CMD=()
  HEAD_GATE_FALSIFIER=()
  HEAD_GATE_BLOCK=()
  HEAD_GATE_COUNT=0
  HEAD_MANIFEST_INVALID_ID=0

  if [[ ! -r "$manifest_file" ]]; then
    return 1
  fi

  while IFS= read -r line || [[ -n "$line" ]]; do
    if [[ "$line" =~ ^-\ id:\ (.*)$ ]]; then
      if [[ "$in_gate" -eq 1 && -n "$cur_id" ]]; then
        HEAD_GATE_ID+=("$cur_id")
        HEAD_GATE_BUDGET+=("$cur_budget")
        HEAD_GATE_CMD+=("$cur_cmd")
        HEAD_GATE_FALSIFIER+=("$cur_falsifier")
        HEAD_GATE_BLOCK+=("$cur_block")
        HEAD_GATE_COUNT=$((HEAD_GATE_COUNT+1))
      fi
      raw_val="${BASH_REMATCH[1]}"
      unquote_yaml_scalar "$raw_val"
      cur_id="$UNQUOTE_OUT"
      if [[ ! "$cur_id" =~ ^[a-z][a-z0-9-]*$ ]]; then
        HEAD_MANIFEST_INVALID_ID=1
        return 2
      fi
      cur_budget='60'
      cur_cmd=''
      cur_falsifier=''
      cur_block="$line"
      in_gate=1
    elif [[ "$in_gate" -eq 1 && "$line" == '  '* ]]; then
      cur_block="${cur_block}|${line}"
      if [[ "$line" =~ ^\ \ budget_s:\ (.*)$ ]]; then
        raw_val="${BASH_REMATCH[1]}"
        unquote_yaml_scalar "$raw_val"
        if [[ "$UNQUOTE_OUT" =~ ^[1-9][0-9]{0,2}$ && "$UNQUOTE_OUT" -le 300 ]]; then
          cur_budget="$UNQUOTE_OUT"
        fi
      elif [[ "$line" =~ ^\ \ command:\ (.*)$ ]]; then
        raw_val="${BASH_REMATCH[1]}"
        unquote_yaml_scalar "$raw_val"
        cur_cmd="$UNQUOTE_OUT"
      elif [[ "$line" =~ ^\ \ falsifier:\ (.*)$ ]]; then
        raw_val="${BASH_REMATCH[1]}"
        unquote_yaml_scalar "$raw_val"
        cur_falsifier="$UNQUOTE_OUT"
      fi
    fi
  done < "$manifest_file"

  if [[ "$in_gate" -eq 1 && -n "$cur_id" ]]; then
    HEAD_GATE_ID+=("$cur_id")
    HEAD_GATE_BUDGET+=("$cur_budget")
    HEAD_GATE_CMD+=("$cur_cmd")
    HEAD_GATE_FALSIFIER+=("$cur_falsifier")
    HEAD_GATE_BLOCK+=("$cur_block")
    HEAD_GATE_COUNT=$((HEAD_GATE_COUNT+1))
  fi

  return 0
}

MAIN_BLOCK_OUT=''
MAIN_BLOCK_FOUND=0
find_main_gate_block() {
  local manifest_file="$1"
  local target_id="$2"
  local line=''
  local cur_id=''
  local raw_val=''
  local collecting=0

  MAIN_BLOCK_OUT=''
  MAIN_BLOCK_FOUND=0

  if [[ ! -r "$manifest_file" ]]; then
    return 0
  fi

  while IFS= read -r line || [[ -n "$line" ]]; do
    if [[ "$line" =~ ^-\ id:\ (.*)$ ]]; then
      if [[ "$collecting" -eq 1 ]]; then
        break
      fi
      raw_val="${BASH_REMATCH[1]}"
      unquote_yaml_scalar "$raw_val"
      cur_id="$UNQUOTE_OUT"
      if [[ "$cur_id" == "$target_id" ]]; then
        MAIN_BLOCK_FOUND=1
        MAIN_BLOCK_OUT="$line"
        collecting=1
      fi
    elif [[ "$collecting" -eq 1 && "$line" == '  '* ]]; then
      MAIN_BLOCK_OUT="${MAIN_BLOCK_OUT}|${line}"
    elif [[ "$collecting" -eq 1 ]]; then
      break
    fi
  done < "$manifest_file"
}

cmd_mentions_exact_path() {
  local cmd_str="$1"
  local target_path="$2"
  local tok=''
  local matched=1
  declare -a tok_arr=()

  if [[ -n "$cmd_str" && -n "$target_path" ]]; then
    read -r -a tok_arr <<< "$cmd_str"
    for tok in "${tok_arr[@]}"; do
      if [[ "$tok" == "$target_path" || "$tok" == "./${target_path}" ]]; then
        matched=0
        break
      fi
    done
  fi
  return "$matched"
}

run_edit_shadow() {
  local out_path="$1"
  local repo_dir="$2"
  local manifest_arg="$3"
  local sandbox_runner="$4"
  local base_sha="$5"
  local head_sha="$6"

  local changed_raw=''
  local changed_file=''
  local path_line=''
  local has_gate_edit=0
  local run_all_flag=0
  local work_dir=''
  local work_idx=''
  local head_manifest=''
  local main_manifest=''
  local ran_file=''
  local merge_rc=0
  local parse_rc=0
  local idx=0
  local gid=''
  local gbudget=''
  local gcmd=''
  local gfalsifier=''
  local gblock=''
  local is_edited=0
  local path_attributed=0
  local edited_count=0
  local out_buf=''
  declare -a edited_idx=()

  TMP_ROOT="$(mktemp -d)"
  changed_raw="${TMP_ROOT}/changed.raw"
  changed_file="${TMP_ROOT}/changed.txt"
  work_dir="${TMP_ROOT}/work"
  work_idx="${TMP_ROOT}/work.idx"
  main_manifest="${TMP_ROOT}/main-manifest.yaml"
  ran_file="${TMP_ROOT}/ran.txt"
  out_buf="${TMP_ROOT}/edit.out"

  # Clear any pre-existing verdict file before starting so stale verdicts cannot survive.
  : > "$out_path"

  if ! git -C "$repo_dir" cat-file -e "${base_sha}^{commit}" 2>/dev/null || ! git -C "$repo_dir" cat-file -e "${head_sha}^{commit}" 2>/dev/null; then
    {
      printf 'SHADOW all UNMEASURED setup 0s/60s sha=%s base=%s -- base or head commit not found\n' "$head_sha" "$base_sha"
      printf 'count=0\n'
    } > "$out_path"
    return 0
  fi

  # Compute merged tree first so changed paths compare base against merged_tree (not base..head).
  if compute_merged_tree "$repo_dir" "$base_sha" "$head_sha"; then
    merge_rc=0
  else
    merge_rc=$?
  fi
  if [[ "$merge_rc" -eq 2 || "$MERGE_CONFLICT" -eq 1 ]]; then
    {
      printf 'SHADOW all UNMEASURED conflict 0s/60s sha=%s base=%s -- merge conflict between base and head\n' "$head_sha" "$base_sha"
      printf 'count=0\n'
    } > "$out_path"
    return 0
  fi
  if [[ "$merge_rc" -ne 0 || -z "$MERGE_TREE_SHA" ]]; then
    {
      printf 'SHADOW all UNMEASURED setup 0s/60s sha=%s base=%s -- failed to compute merged tree\n' "$head_sha" "$base_sha"
      printf 'count=0\n'
    } > "$out_path"
    return 0
  fi

  if ! compute_changed_paths "$MERGE_TREE_REPO" "$base_sha" "$head_sha" "$MERGE_TREE_SHA" "$changed_file"; then
    {
      printf 'SHADOW all UNMEASURED setup 0s/60s sha=%s base=%s -- failed to compute changed paths or unsupported control char in path\n' "$head_sha" "$base_sha"
      printf 'count=0\n'
    } > "$out_path"
    return 0
  fi

  while IFS= read -r path_line; do
    case "$path_line" in
      .gates/* | .github/*)
        has_gate_edit=1
        ;;
      *) ;;
    esac
    case "$path_line" in
      .gates/gate-run.sh | .gates/gate-wrapper.sh | .gates/gate-edit.sh | .gates/gate-render.sh | .github/*)
        run_all_flag=1
        ;;
      *) ;;
    esac
  done < "$changed_file"

  if [[ "$has_gate_edit" -eq 0 ]]; then
    printf 'na\n' > "$out_path"
    return 0
  fi

  if ! check_pc6_tree "$MERGE_TREE_REPO" "$MERGE_TREE_SHA" || ! check_pc6_tree "$MERGE_TREE_REPO" "$head_sha"; then
    {
      printf 'SHADOW all UNMEASURED setup 0s/60s sha=%s base=%s -- PC6 refused symlink or submodule\n' "$head_sha" "$base_sha"
      printf 'count=0\n'
    } > "$out_path"
    return 0
  fi

  install -d "$work_dir"
  GIT_INDEX_FILE="$work_idx" git -C "$MERGE_TREE_REPO" read-tree "$MERGE_TREE_SHA"
  GIT_INDEX_FILE="$work_idx" git -C "$MERGE_TREE_REPO" checkout-index -a -f --prefix="${work_dir}/"

  if [[ -n "$manifest_arg" ]]; then
    head_manifest="$manifest_arg"
  else
    head_manifest="${work_dir}/.gates/gates.yaml"
  fi

  if parse_head_manifest "$head_manifest"; then
    parse_rc=0
  else
    parse_rc=$?
  fi
  if [[ "$parse_rc" -eq 2 || "$HEAD_MANIFEST_INVALID_ID" -eq 1 ]]; then
    {
      printf 'SHADOW invalid-id UNMEASURED setup 0s/60s sha=%s base=%s -- invalid gate id in head manifest\n' "$head_sha" "$base_sha"
      printf 'count=1\n'
    } > "$out_path"
    return 0
  fi
  if [[ "$parse_rc" -ne 0 || "$HEAD_GATE_COUNT" -eq 0 ]]; then
    {
      printf 'SHADOW all UNMEASURED setup 0s/60s sha=%s base=%s -- head manifest unreadable or empty\n' "$head_sha" "$base_sha"
      printf 'count=0\n'
    } > "$out_path"
    return 0
  fi

  if ! git -C "$MERGE_TREE_REPO" show "${base_sha}:.gates/gates.yaml" > "$main_manifest" 2>/dev/null; then
    : > "$main_manifest"
  fi

  # Per-path attribution: any changed .gates/** file (other than gates.yaml) that is not
  # attributed to at least one specific gate by exact command token or falsifier path
  # triggers ALL gates (§7.2).
  if [[ "$run_all_flag" -eq 0 ]]; then
    while IFS= read -r path_line; do
      case "$path_line" in
        .gates/gates.yaml) continue ;;
        .gates/*)
          path_attributed=0
          idx=0
          while [[ "$idx" -lt "$HEAD_GATE_COUNT" ]]; do
            gcmd="${HEAD_GATE_CMD[$idx]}"
            gfalsifier="${HEAD_GATE_FALSIFIER[$idx]}"
            if cmd_mentions_exact_path "$gcmd" "$path_line"; then
              path_attributed=1
            elif [[ -n "$gfalsifier" && ( "$gfalsifier" == "$path_line" || "$gfalsifier" == "./${path_line}" ) ]]; then
              path_attributed=1
            fi
            idx=$((idx+1))
          done
          if [[ "$path_attributed" -eq 0 ]]; then
            run_all_flag=1
            break
          fi
          ;;
        *) ;;
      esac
    done < "$changed_file"
  fi

  idx=0
  while [[ "$idx" -lt "$HEAD_GATE_COUNT" ]]; do
    gid="${HEAD_GATE_ID[$idx]}"
    gcmd="${HEAD_GATE_CMD[$idx]}"
    gfalsifier="${HEAD_GATE_FALSIFIER[$idx]}"
    gblock="${HEAD_GATE_BLOCK[$idx]}"
    is_edited=0

    if [[ "$run_all_flag" -eq 1 ]]; then
      is_edited=1
    else
      find_main_gate_block "$main_manifest" "$gid"
      if [[ "$MAIN_BLOCK_FOUND" -eq 0 || "$MAIN_BLOCK_OUT" != "$gblock" ]]; then
        is_edited=1
      fi
      if [[ "$is_edited" -eq 0 ]]; then
        while IFS= read -r path_line; do
          case "$path_line" in
            .gates/*)
              if cmd_mentions_exact_path "$gcmd" "$path_line" || [[ -n "$gcmd" && "$gcmd" == *"$path_line"* ]]; then
                is_edited=1
              elif [[ -n "$gfalsifier" && "$gfalsifier" == *"$path_line"* ]]; then
                is_edited=1
              fi
              ;;
            *) ;;
          esac
        done < "$changed_file"
      fi
    fi

    if [[ "$is_edited" -eq 1 ]]; then
      edited_idx+=("$idx")
    fi
    idx=$((idx+1))
  done

  # Fail-closed: if .gates/** changed but no specific gate matched, run all gates.
  if [[ "${#edited_idx[@]}" -eq 0 ]]; then
    idx=0
    while [[ "$idx" -lt "$HEAD_GATE_COUNT" ]]; do
      edited_idx+=("$idx")
      idx=$((idx+1))
    done
  fi

  : > "$out_buf"
  edited_count=0

  for idx in "${edited_idx[@]}"; do
    gid="${HEAD_GATE_ID[$idx]}"
    gbudget="${HEAD_GATE_BUDGET[$idx]}"
    gcmd="${HEAD_GATE_CMD[$idx]}"
    edited_count=$((edited_count+1))
    run_one_shadow_gate "$gid" "$gbudget" "$gcmd" "$sandbox_runner" "$work_dir" "$ran_file" "$head_sha" "$base_sha" "$out_buf"
  done

  printf 'count=%s\n' "$edited_count" >> "$out_buf"
  while IFS= read -r oline || [[ -n "$oline" ]]; do
    printf '%s\n' "$oline"
  done < "$out_buf" > "$out_path"
  return 0
}

run_one_shadow_gate() {
  local gid="$1"
  local gbudget="$2"
  local gcmd="$3"
  local sandbox_runner="$4"
  local work_dir="$5"
  local ran_file="$6"
  local head_sha="$7"
  local base_sha="$8"
  local out_buf="$9"
  local start_epoch=0
  local end_epoch=0
  local elapsed=0
  local run_rc=0
  local ran_count=0
  local raw_ran=''

  if [[ -z "$sandbox_runner" ]]; then
    printf 'SHADOW %s UNMEASURED setup 0s/%ss sha=%s base=%s -- no sandbox runner configured\n' "$gid" "$gbudget" "$head_sha" "$base_sha" >> "$out_buf"
    return 0
  fi

  if [[ -z "$gcmd" ]]; then
    printf 'SHADOW %s UNMEASURED setup 0s/%ss sha=%s base=%s -- missing command in head manifest\n' "$gid" "$gbudget" "$head_sha" "$base_sha" >> "$out_buf"
    return 0
  fi

  : > "$ran_file"
  start_epoch="$(date +%s)"
  if "$sandbox_runner" --work-dir "$work_dir" --budget "$gbudget" --gate "$gid" --shard '1/1' --scope 'full' --head-copies "$work_dir" --ran-file "$ran_file" -- "$gcmd" >/dev/null 2>&1; then
    run_rc=0
  else
    run_rc=$?
  fi
  end_epoch="$(date +%s)"
  elapsed=$((end_epoch-start_epoch))
  if [[ "$elapsed" -lt 0 ]]; then
    elapsed=0
  fi

  ran_count=0
  if [[ -r "$ran_file" ]]; then
    if IFS= read -r raw_ran < "$ran_file"; then
      if [[ "$raw_ran" =~ ^[0-9]+$ ]]; then
        ran_count="$raw_ran"
      fi
    fi
  fi

  if [[ "$run_rc" -eq 124 || "$elapsed" -gt "$gbudget" ]]; then
    printf 'SHADOW %s UNMEASURED timeout %ss/%ss sha=%s base=%s -- timed out\n' "$gid" "$elapsed" "$gbudget" "$head_sha" "$base_sha" >> "$out_buf"
  elif [[ "$run_rc" -eq 0 ]]; then
    if [[ "$ran_count" -ge 1 ]]; then
      printf 'SHADOW %s PASS ok %ss/%ss sha=%s base=%s -- exit 0 within budget\n' "$gid" "$elapsed" "$gbudget" "$head_sha" "$base_sha" >> "$out_buf"
    else
      printf 'SHADOW %s UNMEASURED setup %ss/%ss sha=%s base=%s -- exit 0 with ran=0\n' "$gid" "$elapsed" "$gbudget" "$head_sha" "$base_sha" >> "$out_buf"
    fi
  elif [[ "$run_rc" -eq 1 || "$run_rc" -eq 134 || "$run_rc" -eq 139 ]]; then
    printf 'SHADOW %s FAIL defect %ss/%ss sha=%s base=%s -- exit %s\n' "$gid" "$elapsed" "$gbudget" "$head_sha" "$base_sha" "$run_rc" >> "$out_buf"
  else
    printf 'SHADOW %s UNMEASURED setup %ss/%ss sha=%s base=%s -- exit %s\n' "$gid" "$elapsed" "$gbudget" "$head_sha" "$base_sha" "$run_rc" >> "$out_buf"
  fi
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
  local sha_nongate=''
  local sha_pass=''
  local sha_fail=''
  local sha_shared=''
  local bad_rc=0

  st_root="$(mktemp -d)"
  TMP_ROOT="$st_root"
  st_repo="${st_root}/repo"
  st_runner="${st_root}/mock-sandbox.sh"
  st_out="${st_root}/edit.txt"

  write_self_test_runner "$st_runner"

  git init --quiet "$st_repo"
  git -C "$st_repo" config user.name 'self-test'
  git -C "$st_repo" config user.email 'self-test@local'

  install -d "${st_repo}/.gates" "${st_repo}/src"
  {
    printf 'repo: paiml/self-test\n'
    printf 'runner_owner: infra-cop\n'
    printf 'tool_owner: infra-cop\n'
    printf 'gates:\n'
    printf -- '- id: build\n  kind: must\n  budget_s: 30\n  owner: arbiter-cop\n  command: bash .gates/build.sh\n'
    printf -- '- id: test\n  kind: must\n  budget_s: 30\n  owner: arbiter-cop\n  command: bash .gates/test.sh\n'
    printf -- '- id: lint\n  kind: must\n  budget_s: 30\n  owner: arbiter-cop\n  command: bash .gates/lint.sh\n'
  } > "${st_repo}/.gates/gates.yaml"

  printf '#!/usr/bin/env bash\nexit 0\n' > "${st_repo}/.gates/build.sh"
  printf '#!/usr/bin/env bash\nexit 0\n' > "${st_repo}/.gates/test.sh"
  printf '#!/usr/bin/env bash\nexit 0\n' > "${st_repo}/.gates/lint.sh"
  printf '#!/bin/sh\nexit 0\n' > "${st_repo}/.gates/gate-run.sh"
  chmod +x "${st_repo}/.gates/build.sh" "${st_repo}/.gates/test.sh" "${st_repo}/.gates/lint.sh" "${st_repo}/.gates/gate-run.sh"
  printf 'hello\n' > "${st_repo}/src/app.txt"

  git -C "$st_repo" add .
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'base'
  base_sha="$(git -C "$st_repo" rev-parse HEAD)"

  # 1. Non-gate diff
  git -C "$st_repo" checkout --quiet -b pr-nongate "$base_sha"
  printf 'hello 2\n' > "${st_repo}/src/app.txt"
  git -C "$st_repo" add src/app.txt
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'non-gate edit'
  sha_nongate="$(git -C "$st_repo" rev-parse HEAD)"

  # 2. Passing single gate edit
  git -C "$st_repo" checkout --quiet -b pr-gate-pass "$base_sha"
  printf '#!/usr/bin/env bash\n# updated\nexit 0\n' > "${st_repo}/.gates/build.sh"
  git -C "$st_repo" add .gates/build.sh
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'edit build gate pass'
  sha_pass="$(git -C "$st_repo" rev-parse HEAD)"

  # 3. Failing single gate edit
  git -C "$st_repo" checkout --quiet -b pr-gate-fail "$base_sha"
  printf '#!/usr/bin/env bash\nexit 1\n' > "${st_repo}/.gates/lint.sh"
  git -C "$st_repo" add .gates/lint.sh
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'edit lint gate fail'
  sha_fail="$(git -C "$st_repo" rev-parse HEAD)"

  # 4. Shared tooling edit
  git -C "$st_repo" checkout --quiet -b pr-shared "$base_sha"
  printf '#!/bin/sh\n# shared change\nexit 0\n' > "${st_repo}/.gates/gate-run.sh"
  git -C "$st_repo" add .gates/gate-run.sh
  git -C "$st_repo" -c core.hooksPath=/dev/null commit --quiet -m 'edit shared gate-run.sh'
  sha_shared="$(git -C "$st_repo" rev-parse HEAD)"

  # Assert 1: non-gate diff writes na
  GATE_BASE="$base_sha" GATE_HEAD="$sha_nongate" bash "$self_script" --out "$st_out" --repo "$st_repo" --sandbox-runner "$st_runner"
  if ! grep -qxF 'na' "$st_out"; then
    printf 'SELF-TEST FAIL: non-gate diff expected na\n' >&2
    exit 1
  fi

  # Assert 2: passing gate edit writes SHADOW build PASS + count=1
  GATE_BASE="$base_sha" GATE_HEAD="$sha_pass" bash "$self_script" --out "$st_out" --repo "$st_repo" --sandbox-runner "$st_runner"
  if ! grep -q '^SHADOW build PASS ok ' "$st_out" || ! grep -qxF 'count=1' "$st_out"; then
    printf 'SELF-TEST FAIL: gate pass expected SHADOW build PASS + count=1\n' >&2
    exit 1
  fi

  # Assert 3: failing gate edit writes SHADOW lint FAIL + count=1
  GATE_BASE="$base_sha" GATE_HEAD="$sha_fail" bash "$self_script" --out "$st_out" --repo "$st_repo" --sandbox-runner "$st_runner"
  if ! grep -q '^SHADOW lint FAIL defect ' "$st_out" || ! grep -qxF 'count=1' "$st_out"; then
    printf 'SELF-TEST FAIL: gate fail expected SHADOW lint FAIL + count=1\n' >&2
    exit 1
  fi

  # Assert 4: shared tooling edit runs all 3 gates
  GATE_BASE="$base_sha" GATE_HEAD="$sha_shared" bash "$self_script" --out "$st_out" --repo "$st_repo" --sandbox-runner "$st_runner"
  if ! grep -qxF 'count=3' "$st_out"; then
    printf 'SELF-TEST FAIL: shared edit expected count=3\n' >&2
    exit 1
  fi

  # Assert 5: absent sandbox runner fails closed
  GATE_BASE="$base_sha" GATE_HEAD="$sha_pass" bash "$self_script" --out "$st_out" --repo "$st_repo"
  if ! grep -q '^SHADOW build UNMEASURED setup ' "$st_out"; then
    printf 'SELF-TEST FAIL: absent runner expected SHADOW build UNMEASURED\n' >&2
    exit 1
  fi

  # Assert 6: bad usage exits 3
  if bash "$self_script" --unknown-flag >/dev/null 2>&1; then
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
  local out_path=''
  local repo_dir='.'
  local manifest_arg=''
  local sandbox_runner=''
  local self_test=0
  local base_sha="${GATE_BASE:-}"
  local head_sha="${GATE_HEAD:-}"

  if [[ "$#" -eq 0 ]]; then
    die_usage 'no arguments provided'
  fi

  while [[ "$#" -gt 0 ]]; do
    case "$1" in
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
      --self-test)
        self_test=1; shift ;;
      *)
        die_usage "unknown option: $1" ;;
    esac
  done

  if [[ "$self_test" -eq 1 ]]; then
    if [[ -n "$out_path" || -n "$manifest_arg" || -n "$sandbox_runner" ]]; then
      die_usage '--self-test cannot be combined with other options'
    fi
    run_self_test
  fi

  if [[ -z "$out_path" ]]; then
    die_usage '--out is required and must be non-empty'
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

  run_edit_shadow "$out_path" "$repo_dir" "$manifest_arg" "$sandbox_runner" "$base_sha" "$head_sha"
}

main "$@"
