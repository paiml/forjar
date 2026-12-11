#!/usr/bin/env bash
# admit-static.sh: GATE-FLOW-001 Stage 1 static gate admission (R20 / §7.1 / §10 M2).
# Validates .gates/gates.yaml against owner roster and scripts dir.
# NEVER calls pmat (Stage 1 static check only).
#
# Exit codes:
#   0  all gates and manifest checks admitted (PASS)
#   1  one or more gates or manifest checks FAILED
#   2  UNMEASURED (required tool e.g. bashrs absent; fail-closed)
#   3  usage or input error

set -euo pipefail

MAX_GATE_BUDGET=300
MAX_MUST_SUM=600
MAX_MUST_GATES=5
CHECK_OR_TRUE=1
CHECK_INERT=1
CHECK_ARGV0_ALLOWLIST=1

SELF_TEST_DIR=""
cleanup_self_test() {
  if [[ -n "${SELF_TEST_DIR}" ]]; then
    rm -rf "${SELF_TEST_DIR:?}"
  fi
}
trap cleanup_self_test EXIT

usage() {
  printf 'usage: %s --manifest <path> --owners <path> --scripts-dir <dir> | --self-test\n' "$0" >&2
}

# Pure-bash trim and unquote into global _VAL (zero subshell forks)
_VAL=""
trim_val() {
  local v="$1"
  while [[ "${v}" == ' '* || "${v}" == $'\t'* ]]; do
    v="${v#?}"
  done
  while [[ "${v}" == *' ' || "${v}" == *$'\t' || "${v}" == *$'\r' ]]; do
    v="${v%?}"
  done
  _VAL="${v}"
}

strip_quotes_val() {
  local v="$1"
  local first=""
  local last=""
  if [[ "${#v}" -ge 2 ]]; then
    first="${v:0:1}"
    last="${v: -1}"
    if [[ "${first}" == '"' && "${last}" == '"' ]]; then
      v="${v#\"}"
      v="${v%\"}"
    elif [[ "${first}" == "'" && "${last}" == "'" ]]; then
      v="${v#\'}"
      v="${v%\'}"
    fi
  fi
  _VAL="${v}"
}

is_block_scalar() {
  local raw="$1"
  local pat_bs='^[|>][0-9+-]*([[:space:]]*#.*)?$'
  if grep -Eq "${pat_bs}" <<<"${raw}"; then
    return 0
  fi
  return 1
}

_INDENT=0
count_leading_spaces() {
  local str_val="$1"
  _INDENT=0
  while [[ "${str_val}" == ' '* ]]; do
    str_val="${str_val# }"
    _INDENT=$((_INDENT + 1))
  done
}

_QUOTE_ERR=""
check_scalar_quoting() {
  local raw="$1"
  local first=""
  local last=""
  local bkslash='\'
  _QUOTE_ERR=""
  if [[ -z "${raw}" ]]; then
    return 0
  fi
  first="${raw:0:1}"
  last="${raw: -1}"
  if [[ "${first}" == '"' || "${last}" == '"' ]]; then
    if [[ "${#raw}" -lt 2 || "${first}" != '"' || "${last}" != '"' ]]; then
      _QUOTE_ERR="unbalanced double quote in scalar"
      return 1
    fi
    if [[ "${raw}" == *"${bkslash}"* ]]; then
      _QUOTE_ERR="backslash inside double-quoted scalar forbidden"
      return 1
    fi
  elif [[ "${first}" == "'" || "${last}" == "'" ]]; then
    if [[ "${#raw}" -lt 2 || "${first}" != "'" || "${last}" != "'" ]]; then
      _QUOTE_ERR="unbalanced single quote in scalar"
      return 1
    fi
  fi
  return 0
}

has_yaml_anchor_or_alias() {
  local raw="$1"
  local pat_anc='(^|[[:space:]])&[A-Za-z0-9_-]+'
  local pat_ali='(^|[[:space:]])\*[A-Za-z0-9_-]+'
  case "${raw}" in
    '&'* | '*'* | '!'* | '['* | '{'*)
      return 0
      ;;
    *)
      ;;
  esac
  if grep -Eq "${pat_anc}" <<<"${raw}"; then
    return 0
  fi
  if grep -Eq "${pat_ali}" <<<"${raw}"; then
    return 0
  fi
  return 1
}

is_safe_rel_path() {
  local p="$1"
  if [[ -z "${p}" ]]; then
    return 1
  fi
  case "${p}" in
    /* | *../* | */.. | .. | *..*)
      return 1
      ;;
    *)
      return 0
      ;;
  esac
}

owner_in_roster() {
  local candidate="$1"
  local roster_file="$2"
  local line=""
  if [[ -z "${candidate}" ]]; then
    return 1
  fi
  case "${candidate}" in
    tbd | TBD | Tbd)
      return 1
      ;;
    *)
      ;;
  esac
  while IFS= read -r line || [[ -n "${line}" ]]; do
    line="${line%%#*}"
    trim_val "${line}"
    if [[ -n "${_VAL}" && "${_VAL}" == "${candidate}" ]]; then
      return 0
    fi
  done <"${roster_file}"
  return 1
}

_SYNTAX_ERR=""
_BASHRS_STATE="P"
_BASHRS_ERR=""
check_shell_script() {
  local script_path="$1"
  local label="$2"
  _SYNTAX_ERR=""
  _BASHRS_ERR=""
  if ! bash -n "${script_path}" >/dev/null 2>&1; then
    _SYNTAX_ERR="bash -n failed for ${label}"
  fi
  if ! command -v bashrs >/dev/null 2>&1; then
    _BASHRS_STATE="U"
    _BASHRS_ERR="bashrs not found on PATH"
  else
    if ! bashrs lint "${script_path}" >/dev/null 2>&1; then
      _BASHRS_STATE="F"
      _BASHRS_ERR="bashrs lint failed for ${label}"
    fi
  fi
}

is_shell_file() {
  local fpath="$1"
  local first_line=""
  case "${fpath}" in
    *.sh)
      return 0
      ;;
    *)
      ;;
  esac
  IFS= read -r first_line <"${fpath}" || true
  case "${first_line}" in
    '#!'*sh* | '#!'*bash*)
      return 0
      ;;
    *)
      return 1
      ;;
  esac
}

_VIOL=""
scan_text_violations() {
  local text="$1"
  local pat_agg='(gate-verdict|needs:|needs\.[A-Za-z0-9_-]+\.result|\bgh[[:space:]]+run\b)'
  local pat_ortrue='(\|\|[[:space:]]*(:|true|exit[[:space:]]+0)($|[[:space:]]|[;|&)])|(^|[^|])\|[[:space:]]*(true|:)($|[[:space:]]|[;|&)])|;[[:space:]]*(true|:|exit[[:space:]]+0)($|[[:space:]]|[;|&)])|c[o]ntinue-on-error|--skip\b|--no-verify\b)'
  local pat_secret='(secrets\.|GITHUB_TOKEN|GH_TOKEN|AWS[_]SECRET|CARGO_REGISTRY_TOKEN)'
  local pat_ssh='(^|[^A-Za-z0-9_-])ssh([[:space:]]|$)'
  local pat_host='(^|[^A-Za-z0-9_-])(lambda-labs|intel|gx10|kfocus|t2fw13|mini)($|[^A-Za-z0-9_-])'
  local pat_login='(\bgh[[:space:]]+auth\b|\bclaude[[:space:]]+login\b|/home/|/opt/|/mnt/)'
  _VIOL=""

  # Rule 4: Not an aggregator
  if grep -Eq "${pat_agg}" <<<"${text}"; then
    _VIOL="${_VIOL:+${_VIOL}; }aggregator reference forbidden"
  fi

  # Rule 5: No || true or continue-on-error (or --skip / --no-verify)
  if [[ "${CHECK_OR_TRUE}" -eq 1 ]]; then
    if grep -Eq "${pat_ortrue}" <<<"${text}"; then
      _VIOL="${_VIOL:+${_VIOL}; }|| true / continue-on-error forbidden"
    fi
  fi

  # Rule 6: No secret reference
  if grep -Eq "${pat_secret}" <<<"${text}"; then
    _VIOL="${_VIOL:+${_VIOL}; }secret reference forbidden"
  fi

  # Rule 7: No named host or ambient login
  if grep -Eq "${pat_ssh}" <<<"${text}"; then
    _VIOL="${_VIOL:+${_VIOL}; }ssh command forbidden"
  fi
  if grep -Eq "${pat_host}" <<<"${text}"; then
    _VIOL="${_VIOL:+${_VIOL}; }named host forbidden"
  fi
  if grep -Eq "${pat_login}" <<<"${text}"; then
    _VIOL="${_VIOL:+${_VIOL}; }ambient login or host path forbidden"
  fi
}

scan_file_violations() {
  local fpath="$1"
  local pat_agg='(gate-verdict|needs:|needs\.[A-Za-z0-9_-]+\.result|\bgh[[:space:]]+run\b)'
  local pat_ortrue='(\|\|[[:space:]]*(:|true|exit[[:space:]]+0)($|[[:space:]]|[;|&)])|(^|[^|])\|[[:space:]]*(true|:)($|[[:space:]]|[;|&)])|;[[:space:]]*(true|:|exit[[:space:]]+0)($|[[:space:]]|[;|&)])|c[o]ntinue-on-error|--skip\b|--no-verify\b)'
  local pat_secret='(secrets\.|GITHUB_TOKEN|GH_TOKEN|AWS[_]SECRET|CARGO_REGISTRY_TOKEN)'
  local pat_ssh='(^|[^A-Za-z0-9_-])ssh([[:space:]]|$)'
  local pat_host='(^|[^A-Za-z0-9_-])(lambda-labs|intel|gx10|kfocus|t2fw13|mini)($|[^A-Za-z0-9_-])'
  local pat_login='(\bgh[[:space:]]+auth\b|\bclaude[[:space:]]+login\b|/home/|/opt/|/mnt/)'
  _VIOL=""

  if grep -Eq "${pat_agg}" "${fpath}"; then
    _VIOL="${_VIOL:+${_VIOL}; }aggregator reference forbidden"
  fi
  if [[ "${CHECK_OR_TRUE}" -eq 1 ]]; then
    if grep -Eq "${pat_ortrue}" "${fpath}"; then
      _VIOL="${_VIOL:+${_VIOL}; }|| true / continue-on-error forbidden"
    fi
  fi
  if grep -Eq "${pat_secret}" "${fpath}"; then
    _VIOL="${_VIOL:+${_VIOL}; }secret reference forbidden"
  fi
  if grep -Eq "${pat_ssh}" "${fpath}"; then
    _VIOL="${_VIOL:+${_VIOL}; }ssh command forbidden"
  fi
  if grep -Eq "${pat_host}" "${fpath}"; then
    _VIOL="${_VIOL:+${_VIOL}; }named host forbidden"
  fi
  if grep -Eq "${pat_login}" "${fpath}"; then
    _VIOL="${_VIOL:+${_VIOL}; }ambient login or host path forbidden"
  fi
}

# PC5 strict allowlist for inert header
_INERT_ERR=""
check_inert_header() {
  local inert_val="$1"
  local tok=""
  _INERT_ERR=""
  if [[ "${CHECK_INERT}" -ne 1 || -z "${inert_val}" ]]; then
    return 0
  fi
  local -a tokens=()
  read -r -a tokens <<<"${inert_val}"
  for tok in "${tokens[@]}"; do
    case "${tok}" in
      'docs/**/*.png' | 'docs/**/*.svg' | 'LICENSE*' | '.gitignore')
        ;;
      *)
        _INERT_ERR="${_INERT_ERR:+${_INERT_ERR}; }inert pattern '${tok}' not in PC5 allowlist"
        ;;
    esac
  done
}

# Globals populated during manifest parse and validation
TOTAL_GATES=0
MUST_GATES=0
MUST_BUDGET_SUM=0
HAS_CORE_BUILD=0
HAS_CORE_TEST=0
HAS_CORE_LINT=0
ANY_FAIL=0
ANY_UNMEASURED=0
SEEN_GATE_IDS=" "

# Current gate block state
IN_GATE=0
G_ID=""
G_KIND=""
G_COMMAND=""
G_BUDGET=""
G_OWNER=""
G_ANDON=""
G_FALSIFIER=""
G_SEEN_KEYS=" "
G_PARSE_ERR=""

reset_gate() {
  IN_GATE=0
  G_ID=""
  G_KIND=""
  G_COMMAND=""
  G_BUDGET=""
  G_OWNER=""
  G_ANDON=""
  G_FALSIFIER=""
  G_SEEN_KEYS=" "
  G_PARSE_ERR=""
}

record_gate_kv() {
  local key="$1"
  local raw_val="$2"
  local val=""

  if [[ -z "${raw_val}" ]]; then
    G_PARSE_ERR="${G_PARSE_ERR:+${G_PARSE_ERR}; }empty value forbidden for gate key '${key}'"
    return 0
  fi

  if is_block_scalar "${raw_val}"; then
    G_PARSE_ERR="${G_PARSE_ERR:+${G_PARSE_ERR}; }block scalar forbidden for key '${key}'"
    return 0
  fi

  if ! check_scalar_quoting "${raw_val}"; then
    G_PARSE_ERR="${G_PARSE_ERR:+${G_PARSE_ERR}; }${_QUOTE_ERR} for key '${key}'"
    return 0
  fi

  if has_yaml_anchor_or_alias "${raw_val}"; then
    G_PARSE_ERR="${G_PARSE_ERR:+${G_PARSE_ERR}; }YAML anchor/alias forbidden for key '${key}'"
    return 0
  fi

  if [[ "${G_SEEN_KEYS}" == *" ${key} "* ]]; then
    G_PARSE_ERR="${G_PARSE_ERR:+${G_PARSE_ERR}; }duplicate key '${key}' in gate block"
    return 0
  fi
  G_SEEN_KEYS="${G_SEEN_KEYS}${key} "

  strip_quotes_val "${raw_val}"
  val="${_VAL}"

  case "${key}" in
    id) G_ID="${val}" ;;
    kind) G_KIND="${val}" ;;
    command) G_COMMAND="${val}" ;;
    budget_s) G_BUDGET="${val}" ;;
    owner) G_OWNER="${val}" ;;
    andon) G_ANDON="${val}" ;;
    falsifier) G_FALSIFIER="${val}" ;;
    when | paths | full_on | shards_full | mutation)
      scan_text_violations "${val}"
      if [[ -n "${_VIOL}" ]]; then
        G_PARSE_ERR="${G_PARSE_ERR:+${G_PARSE_ERR}; }key '${key}': ${_VIOL}"
      fi
      ;;
    *)
      G_PARSE_ERR="${G_PARSE_ERR:+${G_PARSE_ERR}; }unknown gate key '${key}' forbidden"
      ;;
  esac
}

validate_current_gate() {
  local owners_file="$1"
  local scripts_dir="$2"

  if [[ "${IN_GATE}" -ne 1 ]]; then
    return 0
  fi

  TOTAL_GATES=$((TOTAL_GATES + 1))

  local st_budget="P"
  local st_owner="P"
  local st_falsifier="P"
  local st_static="P"
  local st_lint="P"
  local reason_buf=""
  local print_id="${G_ID}"

  if ! command -v bashrs >/dev/null 2>&1; then
    st_lint="U"
    reason_buf="${reason_buf:+${reason_buf}; }bashrs not found on PATH"
  fi

  if [[ -n "${G_PARSE_ERR}" ]]; then
    st_static="F"
    reason_buf="${reason_buf:+${reason_buf}; }${G_PARSE_ERR}"
  fi

  # Strict gate ID validation (prevent ADMIT line injection)
  if [[ -z "${G_ID}" ]]; then
    st_static="F"
    print_id="__missing_id__"
    reason_buf="${reason_buf:+${reason_buf}; }gate id missing"
  elif [[ ! "${G_ID}" =~ ^[a-z][a-z0-9-]*$ ]]; then
    st_static="F"
    print_id="__invalid_id__"
    reason_buf="${reason_buf:+${reason_buf}; }invalid gate id (must match ^[a-z][a-z0-9-]*$)"
  elif [[ "${SEEN_GATE_IDS}" == *" ${G_ID} "* ]]; then
    st_static="F"
    reason_buf="${reason_buf:+${reason_buf}; }duplicate gate id '${G_ID}'"
  else
    SEEN_GATE_IDS="${SEEN_GATE_IDS}${G_ID} "
  fi

  # Kind check (Rule 1 / Rule 4)
  case "${G_KIND}" in
    must)
      MUST_GATES=$((MUST_GATES + 1))
      case "${G_ID}" in
        build) HAS_CORE_BUILD=1 ;;
        test) HAS_CORE_TEST=1 ;;
        lint) HAS_CORE_LINT=1 ;;
        *) ;;
      esac
      ;;
    score)
      ;;
    aggregator)
      st_static="F"
      reason_buf="${reason_buf:+${reason_buf}; }aggregator kind forbidden"
      ;;
    *)
      st_static="F"
      reason_buf="${reason_buf:+${reason_buf}; }invalid kind '${G_KIND}' (must be must or score)"
      ;;
  esac

  # Budget check (Rule 1 + Defect 7: digit-length cap <= 4, strict decimal integer in 1..MAX_GATE_BUDGET)
  if [[ -z "${G_BUDGET}" ]]; then
    st_budget="F"
    reason_buf="${reason_buf:+${reason_buf}; }budget_s missing"
  elif [[ ! "${G_BUDGET}" =~ ^[1-9][0-9]*$ ]]; then
    st_budget="F"
    reason_buf="${reason_buf:+${reason_buf}; }budget_s '${G_BUDGET}' must be a positive decimal integer without leading zeros"
  elif [[ "${#G_BUDGET}" -gt 4 ]]; then
    st_budget="F"
    reason_buf="${reason_buf:+${reason_buf}; }budget_s '${G_BUDGET}' exceeds max digit length"
  elif [[ "${G_BUDGET}" -gt "${MAX_GATE_BUDGET}" ]]; then
    st_budget="F"
    reason_buf="${reason_buf:+${reason_buf}; }budget_s ${G_BUDGET} exceeds max ${MAX_GATE_BUDGET}"
  elif [[ "${G_KIND}" == "must" ]]; then
    MUST_BUDGET_SUM=$((MUST_BUDGET_SUM + G_BUDGET))
  fi

  # Owner and andon check (Rule 2)
  if [[ -z "${G_OWNER}" ]]; then
    st_owner="F"
    reason_buf="${reason_buf:+${reason_buf}; }owner missing"
  elif ! owner_in_roster "${G_OWNER}" "${owners_file}"; then
    st_owner="F"
    reason_buf="${reason_buf:+${reason_buf}; }owner '${G_OWNER}' not in roster"
  fi

  if [[ -z "${G_ANDON}" ]]; then
    st_owner="F"
    reason_buf="${reason_buf:+${reason_buf}; }andon missing"
  elif ! owner_in_roster "${G_ANDON}" "${owners_file}"; then
    st_owner="F"
    reason_buf="${reason_buf:+${reason_buf}; }andon '${G_ANDON}' not in roster"
  fi

  # Command check (R5 allowlist grammar + R6 positive argv0 allowlist + R7 surgical hardening)
  local -a cmd_argv=()
  if [[ -z "${G_COMMAND}" ]]; then
    st_static="F"
    reason_buf="${reason_buf:+${reason_buf}; }command missing"
  else
    # R5 Fix 1: Strict allowlist character set for command
    local pat_cmd_allow='^[A-Za-z0-9_./=:,@+ -]+$'
    if ! grep -Eq "${pat_cmd_allow}" <<<"${G_COMMAND}"; then
      st_static="F"
      reason_buf="${reason_buf:+${reason_buf}; }command contains character outside allowlist [A-Za-z0-9_./=:,@+ -]"
    fi

    # R6/R8/R9 Positive allowlist for argv0 and per-tool subcommands/flags (fail closed on *)
    read -r -a cmd_argv <<<"${G_COMMAND}"
    local argv0="${cmd_argv[0]:-}"
    local argv1="${cmd_argv[1]:-}"
    local argv2="${cmd_argv[2]:-}"
    local arg_idx=1
    local arg_len="${#cmd_argv[@]}"
    local arg_val=""
    case "${argv0}" in
      *=*)
        st_static="F"
        reason_buf="${reason_buf:+${reason_buf}; }leading VAR= assignment forbidden in command"
        ;;
      cargo)
        local seen_dd=0
        local seen_d_warn=0
        local seen_check=0
        local prev_d=0
        local expect_kind=""
        local pat_posint='^[1-9][0-9]*$'
        local pat_nonneg='^[0-9]+$'
        local pat_t64='^--test-threads=([1-9]|[1-5][0-9]|6[0-4])$'
        local pat_jflag='^(-j|--jobs=)[1-9][0-9]*$'
        local pat_retries='^--retries=[0-9]+$'
        local pat_nt_thr='^--test-threads=[1-9][0-9]*$'
        local pat_dlint='^-D[A-Za-z0-9_:-]+$'
        local pat_lintname='^[A-Za-z0-9_:-]+$'
        local start_idx=2

        case "${argv1}" in
          check | build | test | clippy | fmt)
            start_idx=2
            ;;
          nextest)
            if [[ "${argv2}" != "run" ]]; then
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }cargo nextest requires 'run' subcommand (got '${argv2}')"
              start_idx="${arg_len}"
            else
              start_idx=3
            fi
            ;;
          *)
            st_static="F"
            reason_buf="${reason_buf:+${reason_buf}; }cargo subcommand '${argv1}' not in positive allowlist"
            start_idx="${arg_len}"
            ;;
        esac

        arg_idx="${start_idx}"
        while [[ "${arg_idx}" -lt "${arg_len}" ]]; do
          arg_val="${cmd_argv[${arg_idx}]}"

          # Handle expected value for preceding value-taking flag
          if [[ -n "${expect_kind}" ]]; then
            case "${expect_kind}" in
              val)
                case "${arg_val}" in
                  '' | -* | bash | sh | rbash | dash | zsh | ksh | ash | */bash | */sh | */rbash | */dash | */zsh | */ksh | */ash | /bin/* | /usr/bin/* | /sbin/* | /usr/sbin/*)
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }invalid cargo flag value '${arg_val}'"
                    ;;
                  *)
                    ;;
                esac
                ;;
              path)
                if ! is_safe_rel_path "${arg_val#./}"; then
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }cargo --manifest-path '${arg_val}' must be safe relative"
                fi
                ;;
              posint)
                if ! grep -Eq "${pat_posint}" <<<"${arg_val}"; then
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }cargo numeric flag value '${arg_val}' must be positive integer"
                fi
                ;;
              nonneg)
                if ! grep -Eq "${pat_nonneg}" <<<"${arg_val}"; then
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }cargo --retries value '${arg_val}' must be non-negative integer"
                fi
                ;;
              *)
                ;;
            esac
            expect_kind=""
            arg_idx=$((arg_idx + 1))
            continue
          fi

          # Universal forbidden shell/executable & explicit descriptive error categories
          case "${arg_val}" in
            bash | sh | rbash | dash | zsh | ksh | ash | */bash | */sh | */rbash | */dash | */zsh | */ksh | */ash | /bin/* | /usr/bin/* | /sbin/* | /usr/sbin/*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }forbidden shell or executable argument '${arg_val}'"
              arg_idx=$((arg_idx + 1))
              continue
              ;;
            --version | -V | -V* | --help | -h | -h* | help | --no-run | --list)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }trivially-green flag '${arg_val}' forbidden"
              arg_idx=$((arg_idx + 1))
              continue
              ;;
            -A | -A* | --allow | --allow=* | -W | -W* | --warn | --warn=* | --force-warn | --force-warn=* | --cap-lints | --cap-lints=* | --fix | --allow-dirty | --allow-staged | --allow-no-vcs)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }lint-weakening flag '${arg_val}' forbidden"
              arg_idx=$((arg_idx + 1))
              continue
              ;;
            *)
              ;;
          esac

          # Subcommand-specific STRICT POSITIVE flag allowlists (fail closed on *)
          case "${argv1}" in
            fmt)
              case "${arg_val}" in
                --all) ;;
                --check) seen_check=1 ;;
                -p | --package) expect_kind="val" ;;
                --package=*) ;;
                --manifest-path) expect_kind="path" ;;
                --manifest-path=*)
                  if ! is_safe_rel_path "${arg_val#--manifest-path=}"; then
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }cargo fmt --manifest-path must be safe relative"
                  fi
                  ;;
                --config | --config=* | --config-path | --config-path=* | --emit | --emit=*)
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }fmt config/emit override '${arg_val}' forbidden"
                  ;;
                *)
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }cargo fmt arg '${arg_val}' not in positive allowlist"
                  ;;
              esac
              ;;
            check | build)
              case "${arg_val}" in
                --locked | --offline | --frozen | --workspace | --all-targets | --all-features | --no-default-features | --release | --lib | --quiet | -q | --verbose | -v) ;;
                -p | --package | --features | --target | --profile) expect_kind="val" ;;
                --package=* | --features=* | --target=* | --profile=*) ;;
                -j | --jobs) expect_kind="posint" ;;
                -j* | --jobs=*)
                  if ! grep -Eq "${pat_jflag}" <<<"${arg_val}"; then
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }cargo ${argv1} flag '${arg_val}' not in positive allowlist"
                  fi
                  ;;
                --manifest-path) expect_kind="path" ;;
                --manifest-path=*)
                  if ! is_safe_rel_path "${arg_val#--manifest-path=}"; then
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }cargo --manifest-path must be safe relative"
                  fi
                  ;;
                *)
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }cargo ${argv1} arg '${arg_val}' not in positive allowlist"
                  ;;
              esac
              ;;
            test)
              if [[ "${seen_dd}" -eq 1 ]]; then
                case "${arg_val}" in
                  --nocapture) ;;
                  '--test-thread''s='*)
                    if ! grep -Eq "${pat_t64}" <<<"${arg_val}"; then
                      st_static="F"
                      reason_buf="${reason_buf:+${reason_buf}; }invalid post-separator cargo test arg '${arg_val}'"
                    fi
                    ;;
                  *)
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }post-separator cargo test filter/flag '${arg_val}' forbidden"
                    ;;
                esac
              else
                case "${arg_val}" in
                  --) seen_dd=1 ;;
                  # -p/--package/--manifest-path are intentionally allowed for single-crate/manifest scoping.
                  --locked | --offline | --frozen | --workspace | --all-targets | --all-features | --no-default-features | --release | --quiet | -q | --verbose | -v) ;;
                  -p | --package | --features | --target | --profile) expect_kind="val" ;;
                  --package=* | --features=* | --target=* | --profile=*) ;;
                  -j | --jobs) expect_kind="posint" ;;
                  -j* | --jobs=*)
                    if ! grep -Eq "${pat_jflag}" <<<"${arg_val}"; then
                      st_static="F"
                      reason_buf="${reason_buf:+${reason_buf}; }cargo test flag '${arg_val}' not in positive allowlist"
                    fi
                    ;;
                  --manifest-path) expect_kind="path" ;;
                  --manifest-path=*)
                    if ! is_safe_rel_path "${arg_val#--manifest-path=}"; then
                      st_static="F"
                      reason_buf="${reason_buf:+${reason_buf}; }cargo --manifest-path must be safe relative"
                    fi
                    ;;
                  --lib | --doc | --examples | --bins | --benches | --ignored | --include-ignored)
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }cargo test narrowing flag '${arg_val}' forbidden"
                    ;;
                  -*)
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }cargo test flag '${arg_val}' not in positive allowlist"
                    ;;
                  *)
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }positional test filter '${arg_val}' forbidden in cargo test"
                    ;;
                esac
              fi
              ;;
            nextest)
              case "${arg_val}" in
                # -p/--package/--manifest-path are intentionally allowed for single-crate/manifest scoping.
                --locked | --offline | --frozen | --workspace | --all-targets | --all-features | --no-default-features | --release | --quiet | -q | --verbose | -v) ;;
                -p | --package | --features | --target | --profile) expect_kind="val" ;;
                --package=* | --features=* | --target=* | --profile=*) ;;
                -j | --jobs | --test-threads) expect_kind="posint" ;;
                -j* | --jobs=*)
                  if ! grep -Eq "${pat_jflag}" <<<"${arg_val}"; then
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }cargo nextest flag '${arg_val}' not in positive allowlist"
                  fi
                  ;;
                '--test-thread''s='*)
                  if ! grep -Eq "${pat_nt_thr}" <<<"${arg_val}"; then
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }cargo nextest flag '${arg_val}' not in positive allowlist"
                  fi
                  ;;
                --retries) expect_kind="nonneg" ;;
                --retries=*)
                  if ! grep -Eq "${pat_retries}" <<<"${arg_val}"; then
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }cargo nextest flag '${arg_val}' not in positive allowlist"
                  fi
                  ;;
                --status-level=none | --status-level=fail | --status-level=retry | --status-level=slow | --status-level=leak | --status-level=pass | --status-level=skip | --status-level=all) ;;
                --final-status-level=none | --final-status-level=fail | --final-status-level=retry | --final-status-level=slow | --final-status-level=leak | --final-status-level=pass | --final-status-level=skip | --final-status-level=all) ;;
                --manifest-path) expect_kind="path" ;;
                --manifest-path=*)
                  if ! is_safe_rel_path "${arg_val#--manifest-path=}"; then
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }cargo --manifest-path must be safe relative"
                  fi
                  ;;
                --no-tests | --no-tests=* | -E | -E* | --filter-expr | --filter-expr=* | --run-ignored | --run-ignored=* | --ignored | --partition | --partition=*)
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }cargo nextest filter/no-op flag '${arg_val}' forbidden"
                  ;;
                -*)
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }cargo nextest flag '${arg_val}' not in positive allowlist"
                  ;;
                *)
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }positional test filter '${arg_val}' forbidden in cargo nextest run"
                  ;;
              esac
              ;;
            clippy)
              if [[ "${seen_dd}" -eq 1 ]]; then
                if [[ "${prev_d}" -eq 1 ]]; then
                  prev_d=0
                  if ! grep -Eq "${pat_lintname}" <<<"${arg_val}"; then
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }invalid clippy -D lint '${arg_val}'"
                  elif [[ "${arg_val}" == "warnings" ]]; then
                    seen_d_warn=1
                  fi
                else
                  case "${arg_val}" in
                    -D)
                      prev_d=1
                      ;;
                    -Dwarnings)
                      seen_d_warn=1
                      ;;
                    -D*)
                      if ! grep -Eq "${pat_dlint}" <<<"${arg_val}"; then
                        st_static="F"
                        reason_buf="${reason_buf:+${reason_buf}; }invalid clippy flag '${arg_val}'"
                      fi
                      ;;
                    *)
                      st_static="F"
                      reason_buf="${reason_buf:+${reason_buf}; }clippy post-separator arg '${arg_val}' not in positive allowlist"
                      ;;
                  esac
                fi
              else
                case "${arg_val}" in
                  --) seen_dd=1 ;;
                  --locked | --offline | --frozen | --workspace | --all-targets | --all-features | --no-default-features | --release | --lib | --quiet | -q | --verbose | -v) ;;
                  -p | --package | --features | --target | --profile) expect_kind="val" ;;
                  --package=* | --features=* | --target=* | --profile=*) ;;
                  -j | --jobs) expect_kind="posint" ;;
                  -j* | --jobs=*)
                    if ! grep -Eq "${pat_jflag}" <<<"${arg_val}"; then
                      st_static="F"
                      reason_buf="${reason_buf:+${reason_buf}; }cargo clippy flag '${arg_val}' not in positive allowlist"
                    fi
                    ;;
                  --manifest-path) expect_kind="path" ;;
                  --manifest-path=*)
                    if ! is_safe_rel_path "${arg_val#--manifest-path=}"; then
                      st_static="F"
                      reason_buf="${reason_buf:+${reason_buf}; }cargo --manifest-path must be safe relative"
                    fi
                    ;;
                  *)
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }cargo clippy arg '${arg_val}' not in positive allowlist"
                    ;;
                esac
              fi
              ;;
            *)
              ;;
          esac
          arg_idx=$((arg_idx + 1))
        done

        if [[ -n "${expect_kind}" || "${prev_d}" -eq 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }cargo flag missing required argument"
        fi

        case "${argv1}" in
          clippy)
            if [[ "${seen_d_warn}" -ne 1 ]]; then
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }cargo clippy requires '-- -D warnings' or '-- -Dwarnings'"
            fi
            ;;
          fmt)
            if [[ "${seen_check}" -ne 1 ]]; then
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }cargo fmt requires '--check'"
            fi
            ;;
          *)
            ;;
        esac
        ;;
      rustfmt)
        local rf_check=0
        local rf_has_rust=0
        local rf_expect=""
        while [[ "${arg_idx}" -lt "${arg_len}" ]]; do
          arg_val="${cmd_argv[${arg_idx}]}"
          if [[ -n "${rf_expect}" ]]; then
            case "${rf_expect}" in
              edition)
                case "${arg_val}" in
                  2015 | 2018 | 2021 | 2024) ;;
                  *)
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }invalid rustfmt edition '${arg_val}'"
                    ;;
                esac
                ;;
              color)
                case "${arg_val}" in
                  auto | always | never) ;;
                  *)
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }invalid rustfmt color '${arg_val}'"
                    ;;
                esac
                ;;
              *)
                ;;
            esac
            rf_expect=""
            arg_idx=$((arg_idx + 1))
            continue
          fi
          case "${arg_val}" in
            --check)
              rf_check=1
              ;;
            --edition)
              rf_expect="edition"
              ;;
            --edition=2015 | --edition=2018 | --edition=2021 | --edition=2024)
              ;;
            --color)
              rf_expect="color"
              ;;
            --color=auto | --color=always | --color=never)
              ;;
            --config | --config=* | --config-path | --config-path=* | --emit | --emit=*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }rustfmt config/emit override '${arg_val}' forbidden"
              ;;
            -*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }rustfmt flag '${arg_val}' not in positive allowlist"
              ;;
            *.rs)
              if is_safe_rel_path "${arg_val#./}"; then
                rf_has_rust=1
              else
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }rustfmt target '${arg_val}' must be a safe relative path"
              fi
              ;;
            *)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }rustfmt arg '${arg_val}' not in positive allowlist"
              ;;
          esac
          arg_idx=$((arg_idx + 1))
        done
        if [[ -n "${rf_expect}" ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }rustfmt flag missing value"
        fi
        if [[ "${rf_check}" -ne 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }rustfmt requires '--check'"
        fi
        if [[ "${rf_has_rust}" -ne 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }rustfmt requires at least one safe relative .rs target"
        fi
        ;;
      bashrs)
        local brs_has_sh=0
        local brs_expect_fmt=0
        case "${argv1}" in
          lint | test) ;;
          *)
            st_static="F"
            reason_buf="${reason_buf:+${reason_buf}; }bashrs subcommand '${argv1}' not in positive allowlist (lint|test)"
            ;;
        esac
        arg_idx=2
        while [[ "${arg_idx}" -lt "${arg_len}" ]]; do
          arg_val="${cmd_argv[${arg_idx}]}"
          if [[ "${brs_expect_fmt}" -eq 1 ]]; then
            brs_expect_fmt=0
            case "${arg_val}" in
              text | json | sarif) ;;
              *)
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }invalid bashrs format '${arg_val}'"
                ;;
            esac
            arg_idx=$((arg_idx + 1))
            continue
          fi
          case "${arg_val}" in
            --strict) ;;
            --format)
              brs_expect_fmt=1
              ;;
            --format=text | --format=json | --format=sarif) ;;
            -*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }bashrs flag '${arg_val}' not in positive allowlist"
              ;;
            *.sh)
              if is_safe_rel_path "${arg_val#./}"; then
                brs_has_sh=1
              else
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }bashrs target '${arg_val}' must be a safe relative .sh path"
              fi
              ;;
            *)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }bashrs arg '${arg_val}' not in positive allowlist"
              ;;
          esac
          arg_idx=$((arg_idx + 1))
        done
        if [[ "${brs_expect_fmt}" -eq 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }bashrs --format missing value"
        fi
        if [[ "${brs_has_sh}" -ne 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }bashrs requires at least one safe relative .sh target"
        fi
        ;;
      shellcheck)
        local sc_has_sh=0
        local sc_expect_kind=""
        while [[ "${arg_idx}" -lt "${arg_len}" ]]; do
          arg_val="${cmd_argv[${arg_idx}]}"
          if [[ -n "${sc_expect_kind}" ]]; then
            case "${sc_expect_kind}" in
              fmt)
                case "${arg_val}" in
                  tty | gcc | checkstyle | diff | json1 | json | quiet) ;;
                  *)
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }invalid shellcheck format '${arg_val}'"
                    ;;
                esac
                ;;
              sh)
                case "${arg_val}" in
                  sh | bash | dash | ksh | busybox) ;;
                  *)
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }invalid shellcheck shell '${arg_val}'"
                    ;;
                esac
                ;;
              *)
                ;;
            esac
            sc_expect_kind=""
            arg_idx=$((arg_idx + 1))
            continue
          fi
          case "${arg_val}" in
            bash | sh | rbash | dash | zsh | ksh | ash | */bash | */sh | */rbash | */dash | */zsh | */ksh | */ash | /bin/* | /usr/bin/* | /sbin/* | /usr/sbin/*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }forbidden shell or executable argument '${arg_val}'"
              ;;
            -e | -e* | --exclude | --exclude=* | -i | -i* | --include | --include=* | -S | -S* | --severity | --severity=* | --external-sources | -x | --version | -V | -V* | --help | -h | -h* | help)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }shellcheck suppression/info flag '${arg_val}' forbidden"
              ;;
            -f)
              sc_expect_kind="fmt"
              ;;
            -s)
              sc_expect_kind="sh"
              ;;
            --format=tty | --format=gcc | --format=checkstyle | --format=diff | --format=json1 | --format=json | --format=quiet)
              ;;
            --shell=sh | --shell=bash | --shell=dash | --shell=ksh | --shell=busybox)
              ;;
            --color=auto | --color=always | --color=never)
              ;;
            -*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }shellcheck flag '${arg_val}' not in positive allowlist"
              ;;
            *.sh)
              if is_safe_rel_path "${arg_val#./}"; then
                sc_has_sh=1
              else
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }shellcheck target '${arg_val}' must be a safe relative .sh path"
              fi
              ;;
            *)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }shellcheck arg '${arg_val}' not in positive allowlist"
              ;;
          esac
          arg_idx=$((arg_idx + 1))
        done
        if [[ -n "${sc_expect_kind}" ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }shellcheck flag missing required value"
        fi
        if [[ "${sc_has_sh}" -ne 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }shellcheck requires at least one .sh target"
        fi
        ;;
      forjar)
        local fj_has_target=0
        local fj_expect_file=0
        case "${argv1}" in
          validate | test) ;;
          *)
            st_static="F"
            reason_buf="${reason_buf:+${reason_buf}; }forjar subcommand '${argv1}' not in positive allowlist (validate|test)"
            ;;
        esac
        arg_idx=2
        while [[ "${arg_idx}" -lt "${arg_len}" ]]; do
          arg_val="${cmd_argv[${arg_idx}]}"
          if [[ "${fj_expect_file}" -eq 1 ]]; then
            fj_expect_file=0
            case "${arg_val}" in
              *.yaml | *.yml)
                if is_safe_rel_path "${arg_val#./}"; then
                  fj_has_target=1
                else
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }forjar -f target '${arg_val}' must be a safe relative path"
                fi
                ;;
              *)
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }forjar -f target '${arg_val}' must end in .yaml or .yml"
                ;;
            esac
            arg_idx=$((arg_idx + 1))
            continue
          fi
          case "${arg_val}" in
            bash | sh | rbash | dash | zsh | ksh | ash | */bash | */sh | */rbash | */dash | */zsh | */ksh | */ash | /bin/* | /usr/bin/* | /sbin/* | /usr/sbin/*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }forbidden shell or executable argument '${arg_val}'"
              ;;
            -f | --file)
              fj_expect_file=1
              ;;
            --file=*.yaml | --file=*.yml)
              if is_safe_rel_path "${arg_val#--file=}"; then
                fj_has_target=1
              else
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }forjar --file target must be a safe relative path"
              fi
              ;;
            --strict | --verbose | -v)
              ;;
            -*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }forjar flag '${arg_val}' not in positive allowlist"
              ;;
            *.yaml | *.yml)
              if is_safe_rel_path "${arg_val#./}"; then
                fj_has_target=1
              else
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }forjar target '${arg_val}' must be a safe relative path"
              fi
              ;;
            *)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }forjar target '${arg_val}' must end in .yaml or .yml"
              ;;
          esac
          arg_idx=$((arg_idx + 1))
        done
        if [[ "${fj_expect_file}" -eq 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }forjar -f/--file missing value"
        fi
        if [[ "${fj_has_target}" -ne 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }forjar requires at least one safe relative target"
        fi
        ;;
      pv)
        local pv_has_target=0
        while [[ "${arg_idx}" -lt "${arg_len}" ]]; do
          arg_val="${cmd_argv[${arg_idx}]}"
          case "${arg_val}" in
            bash | sh | rbash | dash | zsh | ksh | ash | */bash | */sh | */rbash | */dash | */zsh | */ksh | */ash | /bin/* | /usr/bin/* | /sbin/* | /usr/sbin/*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }forbidden shell or executable argument '${arg_val}'"
              ;;
            --version | -V | -V* | --help | -h | -h* | help)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }trivially-green flag '${arg_val}' forbidden"
              ;;
            --strict | --format=text | --format=json)
              ;;
            -*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }pv flag '${arg_val}' not in positive allowlist"
              ;;
            *)
              if [[ "${arg_idx}" -ge 2 ]]; then
                if is_safe_rel_path "${arg_val#./}"; then
                  pv_has_target=1
                else
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }pv target '${arg_val}' must be a safe relative path"
                fi
              fi
              ;;
          esac
          arg_idx=$((arg_idx + 1))
        done
        case "${argv1}" in
          validate | check | lint) ;;
          *)
            st_static="F"
            reason_buf="${reason_buf:+${reason_buf}; }pv subcommand '${argv1}' not in positive allowlist (validate|check|lint)"
            ;;
        esac
        if [[ "${pv_has_target}" -ne 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }pv requires at least one safe relative target"
        fi
        ;;
      make)
        local mk_target=0
        local mk_expect_path=0
        local mk_expect_jval=0
        local pat_mk_target='^[A-Za-z0-9_./-]+$'
        local pat_mk_jobs='^(-j|--jobs=)[1-9][0-9]*$'
        while [[ "${arg_idx}" -lt "${arg_len}" ]]; do
          arg_val="${cmd_argv[${arg_idx}]}"
          if [[ "${mk_expect_path}" -eq 1 ]]; then
            mk_expect_path=0
            if ! is_safe_rel_path "${arg_val#./}"; then
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }make path argument '${arg_val}' must be safe relative"
            fi
            arg_idx=$((arg_idx + 1))
            continue
          fi
          if [[ "${mk_expect_jval}" -eq 1 ]]; then
            mk_expect_jval=0
            if [[ ! "${arg_val}" =~ ^[1-9][0-9]*$ ]]; then
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }make -j/--jobs value '${arg_val}' must be a positive integer"
            fi
            arg_idx=$((arg_idx + 1))
            continue
          fi
          case "${arg_val}" in
            --jobs=*)
              if ! grep -Eq "${pat_mk_jobs}" <<<"${arg_val}"; then
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }make flag '${arg_val}' not in positive allowlist"
              fi
              ;;
            *=*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }make variable override '${arg_val}' forbidden"
              ;;
            bash | sh | rbash | dash | zsh | ksh | ash | */bash | */sh | */rbash | */dash | */zsh | */ksh | */ash | /bin/* | /usr/bin/* | /sbin/* | /usr/sbin/*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }forbidden shell or executable argument '${arg_val}'"
              ;;
            -C | -f)
              mk_expect_path=1
              ;;
            -j | --jobs)
              mk_expect_jval=1
              ;;
            -s | --silent | --no-print-directory)
              ;;
            -j*)
              if ! grep -Eq "${pat_mk_jobs}" <<<"${arg_val}"; then
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }make flag '${arg_val}' not in positive allowlist"
              fi
              ;;
            -*)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }make flag '${arg_val}' not in positive allowlist"
              ;;
            *)
              if grep -Eq "${pat_mk_target}" <<<"${arg_val}"; then
                mk_target=1
              else
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }invalid make target '${arg_val}'"
              fi
              ;;
          esac
          arg_idx=$((arg_idx + 1))
        done
        if [[ "${mk_expect_path}" -eq 1 || "${mk_expect_jval}" -eq 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }make flag missing required value"
        fi
        if [[ "${mk_target}" -ne 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }make requires at least one safe target"
        fi
        ;;
      bash | sh)
        case "${argv1}" in
          '' | -*)
            st_static="F"
            reason_buf="${reason_buf:+${reason_buf}; }shell interpreter target '${argv1}' must end in .sh"
            ;;
          *.sh)
            if ! is_safe_rel_path "${argv1#./}"; then
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }shell interpreter target '${argv1}' must be a relative .sh path"
            fi
            ;;
          *)
            st_static="F"
            reason_buf="${reason_buf:+${reason_buf}; }shell interpreter target '${argv1}' must end in .sh"
            ;;
        esac
        ;;
      *.sh)
        case "${argv0}" in
          */*)
            if ! is_safe_rel_path "${argv0#./}"; then
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }path-qualified command '${argv0}' must be a relative .sh path"
            fi
            ;;
          *)
            st_static="F"
            reason_buf="${reason_buf:+${reason_buf}; }direct .sh command '${argv0}' must include '/' (e.g. ./${argv0})"
            ;;
        esac
        ;;
      *)
        if [[ "${CHECK_ARGV0_ALLOWLIST}" -eq 1 ]]; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }command argv0 not in positive allowlist: ${argv0}"
        fi
        ;;
    esac

    # R9 Unified core gate id alignment across ALL tools for must gates
    if [[ "${G_KIND}" == "must" ]]; then
      case "${G_ID}" in
        build)
          case "${argv0}" in
            cargo)
              case "${argv1}" in
                check | build) ;;
                *)
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }core gate 'build' requires cargo check or build (got '${argv1}')"
                  ;;
              esac
              ;;
            make | bash | sh | *.sh) ;;
            *)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }core gate 'build' does not allow tool '${argv0}'"
              ;;
          esac
          ;;
        test)
          case "${argv0}" in
            cargo)
              case "${argv1}" in
                test) ;;
                nextest)
                  if [[ "${argv2}" != "run" ]]; then
                    st_static="F"
                    reason_buf="${reason_buf:+${reason_buf}; }core gate 'test' requires cargo test or cargo nextest run"
                  fi
                  ;;
                *)
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }core gate 'test' requires cargo test or cargo nextest run"
                  ;;
              esac
              ;;
            bashrs | forjar)
              if [[ "${argv1}" != "test" ]]; then
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }core gate 'test' requires '${argv0} test' (got '${argv1}')"
              fi
              ;;
            make | bash | sh | *.sh) ;;
            *)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }core gate 'test' does not allow tool '${argv0}'"
              ;;
          esac
          ;;
        lint)
          case "${argv0}" in
            cargo)
              case "${argv1}" in
                clippy | fmt) ;;
                *)
                  st_static="F"
                  reason_buf="${reason_buf:+${reason_buf}; }core gate 'lint' requires cargo clippy or cargo fmt --check"
                  ;;
              esac
              ;;
            bashrs)
              if [[ "${argv1}" != "lint" ]]; then
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }core gate 'lint' requires 'bashrs lint'"
              fi
              ;;
            forjar)
              if [[ "${argv1}" != "validate" ]]; then
                st_static="F"
                reason_buf="${reason_buf:+${reason_buf}; }core gate 'lint' requires 'forjar validate'"
              fi
              ;;
            rustfmt | shellcheck | pv | make | bash | sh | *.sh) ;;
            *)
              st_static="F"
              reason_buf="${reason_buf:+${reason_buf}; }core gate 'lint' does not allow tool '${argv0}'"
              ;;
          esac
          ;;
        *)
          ;;
      esac
    fi

    scan_text_violations "${G_COMMAND}"
    if [[ -n "${_VIOL}" ]]; then
      st_static="F"
      reason_buf="${reason_buf:+${reason_buf}; }${_VIOL}"
    fi
  fi

  # Falsifier check (Rule 3, Rule 9, Defect 5: must be relative without '..' under scripts-dir)
  local pat_mut='^[[:space:]]*#[[:space:]]*mutation:[[:space:]]*.+'
  if [[ -z "${G_FALSIFIER}" ]]; then
    st_falsifier="F"
    reason_buf="${reason_buf:+${reason_buf}; }falsifier missing"
  elif ! is_safe_rel_path "${G_FALSIFIER}"; then
    st_falsifier="F"
    reason_buf="${reason_buf:+${reason_buf}; }falsifier path must be relative without '..': ${G_FALSIFIER}"
  else
    local fpath="${scripts_dir}/${G_FALSIFIER}"
    if [[ ! -r "${fpath}" ]]; then
      st_falsifier="F"
      reason_buf="${reason_buf:+${reason_buf}; }falsifier unreadable: ${G_FALSIFIER}"
    else
      if ! grep -Eq "${pat_mut}" "${fpath}"; then
        st_falsifier="F"
        reason_buf="${reason_buf:+${reason_buf}; }falsifier missing '# mutation:' line"
      fi
      scan_file_violations "${fpath}"
      if [[ -n "${_VIOL}" ]]; then
        st_falsifier="F"
        reason_buf="${reason_buf:+${reason_buf}; }falsifier ${G_FALSIFIER}: ${_VIOL}"
      fi
      if is_shell_file "${fpath}"; then
        _BASHRS_STATE="${st_lint}"
        check_shell_script "${fpath}" "falsifier ${G_FALSIFIER}"
        if [[ -n "${_SYNTAX_ERR}" ]]; then
          st_falsifier="F"
          reason_buf="${reason_buf:+${reason_buf}; }${_SYNTAX_ERR}"
        fi
        case "${_BASHRS_STATE}" in
          F)
            st_lint="F"
            reason_buf="${reason_buf:+${reason_buf}; }${_BASHRS_ERR}"
            ;;
          U)
            if [[ "${st_lint}" != "F" ]]; then
              st_lint="U"
            fi
            ;;
          *)
            ;;
        esac
      fi
    fi
  fi

  # Referenced gate script check (R7 Fix 1: whole-token .sh validation, no substring extraction)
  local -a cand_scripts=()
  local pat_sh_tok='^[A-Za-z0-9_./-]+\.sh$'
  local wtok=""
  for wtok in "${cmd_argv[@]}"; do
    case "${wtok}" in
      *.sh*)
        if ! grep -Eq "${pat_sh_tok}" <<<"${wtok}"; then
          st_static="F"
          reason_buf="${reason_buf:+${reason_buf}; }invalid .sh token '${wtok}' in command"
        else
          cand_scripts+=("${wtok}")
        fi
        ;;
      *)
        ;;
    esac
  done

  local sc=""
  local sc_rel=""
  local spath=""
  for sc in "${cand_scripts[@]}"; do
    sc_rel="${sc#./}"
    if ! is_safe_rel_path "${sc_rel}"; then
      st_static="F"
      reason_buf="${reason_buf:+${reason_buf}; }referenced script path must be relative without '..': ${sc}"
      continue
    fi
    spath="${scripts_dir}/${sc_rel}"
    if [[ ! -r "${spath}" ]]; then
      st_static="F"
      reason_buf="${reason_buf:+${reason_buf}; }referenced script missing under scripts-dir: ${sc}"
      continue
    fi
    scan_file_violations "${spath}"
    if [[ -n "${_VIOL}" ]]; then
      st_static="F"
      reason_buf="${reason_buf:+${reason_buf}; }script ${sc_rel}: ${_VIOL}"
    fi
    _BASHRS_STATE="${st_lint}"
    check_shell_script "${spath}" "script ${sc_rel}"
    if [[ -n "${_SYNTAX_ERR}" ]]; then
      st_static="F"
      reason_buf="${reason_buf:+${reason_buf}; }${_SYNTAX_ERR}"
    fi
    case "${_BASHRS_STATE}" in
      F)
        st_lint="F"
        reason_buf="${reason_buf:+${reason_buf}; }${_BASHRS_ERR}"
        ;;
      U)
        if [[ "${st_lint}" != "F" ]]; then
          st_lint="U"
        fi
        ;;
      *)
        ;;
    esac
  done

  local verdict="PASS"
  local combined="${st_budget}${st_owner}${st_falsifier}${st_static}${st_lint}"
  case "${combined}" in
    *F*)
      verdict="FAIL"
      ANY_FAIL=1
      ;;
    *U*)
      verdict="UNMEASURED"
      ANY_UNMEASURED=1
      ;;
    *)
      ;;
  esac

  local detail="ok"
  if [[ -n "${reason_buf}" ]]; then
    detail="${reason_buf}"
  fi

  printf 'ADMIT %s %s stage=1 budget=%s owner=%s falsifier=%s static=%s bashrs=%s -- %s\n' "${print_id}" "${verdict}" "${st_budget}" "${st_owner}" "${st_falsifier}" "${st_static}" "${st_lint}" "${detail}"
}

admit_manifest() {
  local manifest_file="$1"
  local owners_file="$2"
  local scripts_dir="$3"

  TOTAL_GATES=0
  MUST_GATES=0
  MUST_BUDGET_SUM=0
  HAS_CORE_BUILD=0
  HAS_CORE_TEST=0
  HAS_CORE_LINT=0
  ANY_FAIL=0
  ANY_UNMEASURED=0
  SEEN_GATE_IDS=" "
  reset_gate

  local inert_val=""
  local inert_seen=0
  local gates_seen=0
  local in_gate_section=0
  local gate_item_indent=-1
  local expected_key_indent=2
  local cur_indent=0
  local man_static="P"
  local man_budget="P"
  local man_reason=""
  local line=""
  local trimmed=""
  local key=""
  local raw_val=""
  local val=""
  local rest=""

  # R3 Fix 3 + R8 NUL byte guard: Reject any NUL, CR, or control char (other than LF/TAB) in manifest
  local raw_len=0
  local nonul_len=0
  raw_len="$(wc -c <"${manifest_file}")"
  nonul_len="$(LC_ALL=C tr -d '\000' <"${manifest_file}" | wc -c)"
  if [[ "${raw_len}" -ne "${nonul_len}" ]]; then
    local nul_bashrs="P"
    if ! command -v bashrs >/dev/null 2>&1; then
      nul_bashrs="U"
    fi
    printf 'ADMIT __manifest__ FAIL stage=1 budget=P owner=P falsifier=P static=F bashrs=%s -- NUL byte forbidden in manifest\n' "${nul_bashrs}"
    return 1
  fi
  local bad_ctrl=""
  bad_ctrl="$(LC_ALL=C tr -d '\011\012\040-\176' <"${manifest_file}")"
  if [[ -n "${bad_ctrl}" ]]; then
    local ctrl_bashrs="P"
    if ! command -v bashrs >/dev/null 2>&1; then
      ctrl_bashrs="U"
    fi
    printf 'ADMIT __manifest__ FAIL stage=1 budget=P owner=P falsifier=P static=F bashrs=%s -- control character or CR forbidden in manifest\n' "${ctrl_bashrs}"
    return 1
  fi

  while IFS= read -r line || [[ -n "${line}" ]]; do
    trim_val "${line}"
    trimmed="${_VAL}"
    if [[ -z "${trimmed}" ]]; then
      continue
    fi
    case "${trimmed}" in
      '#'*)
        continue
        ;;
      *)
        ;;
    esac

    # Reject leading tab indentation (YAML forbids tab indentation)
    if [[ "${line}" == $'\t'* ]]; then
      man_static="F"
      man_reason="${man_reason:+${man_reason}; }tab indentation forbidden in manifest"
      continue
    fi

    # List item opening a new gate block: "- <key>: <val>" (with 1+ spaces after '-')
    if [[ "${trimmed}" =~ ^-[[:space:]]+([A-Za-z_][A-Za-z0-9_]*)[[:space:]]*:(.*)$ ]]; then
      key="${BASH_REMATCH[1]}"
      rest="${BASH_REMATCH[2]}"
      if [[ "${in_gate_section}" -ne 1 ]]; then
        man_static="F"
        man_reason="${man_reason:+${man_reason}; }gate list item outside gates: section forbidden"
        continue
      fi
      count_leading_spaces "${line}"
      cur_indent="${_INDENT}"
      if [[ "${gate_item_indent}" -eq -1 ]]; then
        gate_item_indent="${cur_indent}"
        expected_key_indent=$((gate_item_indent + 2))
      elif [[ "${cur_indent}" -ne "${gate_item_indent}" ]]; then
        man_static="F"
        man_reason="${man_reason:+${man_reason}; }nested or misaligned gate list item (indent ${cur_indent} != ${gate_item_indent})"
        continue
      fi
      validate_current_gate "${owners_file}" "${scripts_dir}"
      reset_gate
      IN_GATE=1
      trim_val "${rest}"
      raw_val="${_VAL}"
      record_gate_kv "${key}" "${raw_val}"
      continue
    fi

    # Bare list item without key:value (e.g. YAML list under inert:) -> non-flat YAML, reject!
    case "${trimmed}" in
      '- '* | '-')
        man_static="F"
        man_reason="${man_reason:+${man_reason}; }non-flat YAML list item forbidden"
        continue
        ;;
      *)
        ;;
    esac

    # Key: value line
    if [[ "${trimmed}" =~ ^([A-Za-z_][A-Za-z0-9_]*)[[:space:]]*:(.*)$ ]]; then
      key="${BASH_REMATCH[1]}"
      rest="${BASH_REMATCH[2]}"
      trim_val "${rest}"
      raw_val="${_VAL}"

      # Top-level key (column 0, no leading whitespace) closes any open gate block and gates: section
      if [[ "${line}" != ' '* && "${line}" != $'\t'* ]]; then
        if [[ "${IN_GATE}" -eq 1 ]]; then
          validate_current_gate "${owners_file}" "${scripts_dir}"
          reset_gate
        fi
        in_gate_section=0
        if [[ "${key}" == "gates" ]]; then
          if [[ "${gates_seen}" -eq 1 ]]; then
            man_static="F"
            man_reason="${man_reason:+${man_reason}; }duplicate gates header forbidden"
          elif [[ -n "${raw_val}" ]]; then
            man_static="F"
            man_reason="${man_reason:+${man_reason}; }gates header must not have inline value"
          else
            gates_seen=1
            in_gate_section=1
          fi
          continue
        fi
        if is_block_scalar "${raw_val}"; then
          man_static="F"
          man_reason="${man_reason:+${man_reason}; }block scalar forbidden for header '${key}'"
          continue
        fi
        if ! check_scalar_quoting "${raw_val}"; then
          man_static="F"
          man_reason="${man_reason:+${man_reason}; }${_QUOTE_ERR} for header '${key}'"
          continue
        fi
        if has_yaml_anchor_or_alias "${raw_val}"; then
          man_static="F"
          man_reason="${man_reason:+${man_reason}; }YAML anchor/alias forbidden for header '${key}'"
          continue
        fi
        strip_quotes_val "${raw_val}"
        val="${_VAL}"
        case "${key}" in
          inert)
            if [[ "${inert_seen}" -eq 1 ]]; then
              man_static="F"
              man_reason="${man_reason:+${man_reason}; }duplicate inert header forbidden"
            elif [[ -z "${val}" ]]; then
              man_static="F"
              man_reason="${man_reason:+${man_reason}; }inert header empty or YAML list form forbidden"
            else
              inert_seen=1
              inert_val="${val}"
            fi
            ;;
          *)
            ;;
        esac
      else
        if [[ "${in_gate_section}" -ne 1 || "${IN_GATE}" -ne 1 ]]; then
          man_static="F"
          man_reason="${man_reason:+${man_reason}; }indented key '${key}' outside gate block"
          continue
        fi
        count_leading_spaces "${line}"
        cur_indent="${_INDENT}"
        if [[ "${cur_indent}" -ne "${expected_key_indent}" ]]; then
          G_PARSE_ERR="${G_PARSE_ERR:+${G_PARSE_ERR}; }misaligned gate key '${key}' (indent ${cur_indent} != ${expected_key_indent})"
          continue
        fi
        record_gate_kv "${key}" "${raw_val}"
      fi
      continue
    fi

    # Any other non-empty, non-comment line is an unparsed continuation / non-flat YAML line
    if [[ "${IN_GATE}" -eq 1 ]]; then
      G_PARSE_ERR="${G_PARSE_ERR:+${G_PARSE_ERR}; }unparsed non-flat YAML line forbidden"
    else
      man_static="F"
      man_reason="${man_reason:+${man_reason}; }unparsed non-flat YAML line forbidden"
    fi
  done <"${manifest_file}"

  validate_current_gate "${owners_file}" "${scripts_dir}"

  # Anti-vacuity: 0 gates checked is a failure
  if [[ "${TOTAL_GATES}" -eq 0 ]]; then
    man_static="F"
    man_reason="${man_reason:+${man_reason}; }zero gates checked (anti-vacuity)"
  fi

  # Header inert PC5 allowlist check
  check_inert_header "${inert_val}"
  if [[ -n "${_INERT_ERR}" ]]; then
    man_static="F"
    man_reason="${man_reason:+${man_reason}; }${_INERT_ERR}"
  fi

  # Must gate count and budget sum
  if [[ "${MUST_GATES}" -gt "${MAX_MUST_GATES}" ]]; then
    man_budget="F"
    man_reason="${man_reason:+${man_reason}; }must gate count ${MUST_GATES} exceeds max ${MAX_MUST_GATES}"
  fi
  if [[ "${MUST_BUDGET_SUM}" -gt "${MAX_MUST_SUM}" ]]; then
    man_budget="F"
    man_reason="${man_reason:+${man_reason}; }must budget_s sum ${MUST_BUDGET_SUM} exceeds max ${MAX_MUST_SUM}"
  fi

  # Core gates check (only when at least 1 gate exists)
  if [[ "${TOTAL_GATES}" -gt 0 ]]; then
    if [[ "${HAS_CORE_BUILD}" -ne 1 || "${HAS_CORE_TEST}" -ne 1 || "${HAS_CORE_LINT}" -ne 1 ]]; then
      man_static="F"
      man_reason="${man_reason:+${man_reason}; }core must gates build/test/lint required"
    fi
  fi

  local man_bashrs="P"
  if ! command -v bashrs >/dev/null 2>&1; then
    man_bashrs="U"
  fi

  if [[ -n "${man_reason}" ]]; then
    ANY_FAIL=1
    printf 'ADMIT __manifest__ FAIL stage=1 budget=%s owner=P falsifier=P static=%s bashrs=%s -- %s\n' "${man_budget}" "${man_static}" "${man_bashrs}" "${man_reason}"
  fi

  if [[ "${ANY_FAIL}" -ne 0 ]]; then
    return 1
  fi
  if [[ "${ANY_UNMEASURED}" -ne 0 ]]; then
    return 2
  fi
  return 0
}

run_self_test() {
  SELF_TEST_DIR="$(mktemp -d)"
  local st_dir="${SELF_TEST_DIR}"
  local st_fail=0

  cat >"${st_dir}/owners.txt" <<'EOF'
arbiter-cop
infra-cop
EOF

  mkdir -p "${st_dir}/scripts"
  cat >"${st_dir}/scripts/f.sh" <<'EOF'
#!/usr/bin/env bash
# mutation: self-test planted defect
set -euo pipefail
printf '%s\n' 'ok'
EOF
  chmod +x "${st_dir}/scripts/f.sh"

  cat >"${st_dir}/good.yaml" <<'EOF'
repo: paiml/self-test
inert: docs/**/*.png LICENSE* .gitignore
gates:
- id: build
  kind: must
  command: cargo check --locked
  budget_s: 120
  owner: arbiter-cop
  andon: arbiter-cop
  falsifier: f.sh
- id: test
  kind: must
  command: cargo nextest run --locked
  budget_s: 180
  owner: arbiter-cop
  andon: arbiter-cop
  falsifier: f.sh
- id: lint
  kind: must
  command: cargo clippy --locked -- -D warnings
  budget_s: 100
  owner: infra-cop
  andon: infra-cop
  falsifier: f.sh
EOF

  if ! admit_manifest "${st_dir}/good.yaml" "${st_dir}/owners.txt" "${st_dir}/scripts" >/dev/null 2>&1; then
    printf 'self-test FAIL: good manifest rejected\n' >&2
    st_fail=1
  fi

  cat >"${st_dir}/empty.yaml" <<'EOF'
repo: paiml/self-test
gates:
EOF
  if admit_manifest "${st_dir}/empty.yaml" "${st_dir}/owners.txt" "${st_dir}/scripts" >/dev/null 2>&1; then
    printf 'self-test FAIL: empty manifest admitted\n' >&2
    st_fail=1
  fi

  sed 's#budget_s: 180#budget_s: 301#' "${st_dir}/good.yaml" >"${st_dir}/bad-budget.yaml"
  if admit_manifest "${st_dir}/bad-budget.yaml" "${st_dir}/owners.txt" "${st_dir}/scripts" >/dev/null 2>&1; then
    printf 'self-test FAIL: budget 301 admitted\n' >&2
    st_fail=1
  fi

  sed 's#cargo check --locked#cargo check --locked || true#' "${st_dir}/good.yaml" >"${st_dir}/bad-ortrue.yaml"
  if admit_manifest "${st_dir}/bad-ortrue.yaml" "${st_dir}/owners.txt" "${st_dir}/scripts" >/dev/null 2>&1; then
    printf 'self-test FAIL: || true admitted\n' >&2
    st_fail=1
  fi

  sed 's#inert: docs/\*\*/\*.png LICENSE\* \.gitignore#inert: Makefile#' "${st_dir}/good.yaml" >"${st_dir}/bad-inert.yaml"
  if admit_manifest "${st_dir}/bad-inert.yaml" "${st_dir}/owners.txt" "${st_dir}/scripts" >/dev/null 2>&1; then
    printf 'self-test FAIL: inert Makefile admitted\n' >&2
    st_fail=1
  fi

  rm -rf "${SELF_TEST_DIR:?}"
  SELF_TEST_DIR=""
  if [[ "${st_fail}" -ne 0 ]]; then
    return 1
  fi
  printf 'ADMIT __self_test__ PASS stage=1 budget=P owner=P falsifier=P static=P bashrs=P -- all self-test checks passed\n'
  return 0
}

main() {
  local manifest_file=""
  local owners_file=""
  local scripts_dir=""
  local do_self_test=0

  if [[ "$#" -eq 0 ]]; then
    usage
    exit 3
  fi

  while [[ "$#" -gt 0 ]]; do
    case "$1" in
      --manifest)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 3
        fi
        manifest_file="$2"
        shift 2
        ;;
      --owners)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 3
        fi
        owners_file="$2"
        shift 2
        ;;
      --scripts-dir)
        if [[ "$#" -lt 2 ]]; then
          usage
          exit 3
        fi
        scripts_dir="$2"
        shift 2
        ;;
      --self-test)
        do_self_test=1
        shift
        ;;
      -h | --help)
        usage
        exit 0
        ;;
      *)
        printf 'error: unknown argument: %s\n' "$1" >&2
        usage
        exit 3
        ;;
    esac
  done

  if [[ "${do_self_test}" -eq 1 ]]; then
    run_self_test
    exit $?
  fi

  if [[ -z "${manifest_file}" || -z "${owners_file}" || -z "${scripts_dir}" ]]; then
    printf 'error: --manifest, --owners, and --scripts-dir are required\n' >&2
    usage
    exit 3
  fi

  if [[ ! -r "${manifest_file}" ]]; then
    printf 'error: manifest unreadable: %s\n' "${manifest_file}" >&2
    exit 3
  fi

  if [[ ! -r "${owners_file}" ]]; then
    printf 'error: owners file unreadable: %s\n' "${owners_file}" >&2
    exit 3
  fi

  if [[ ! -d "${scripts_dir}" || ! -r "${scripts_dir}" ]]; then
    printf 'error: scripts-dir not a readable directory: %s\n' "${scripts_dir}" >&2
    exit 3
  fi

  admit_manifest "${manifest_file}" "${owners_file}" "${scripts_dir}"
}

main "$@"
