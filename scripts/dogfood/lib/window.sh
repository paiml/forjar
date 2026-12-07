#!/usr/bin/env bash
# The release window: PRs merged into main between any two refs, and the
# ticket(s) each PR names (shared by gates A, E, T and release-goal.sh).
# Sourced, never executed directly. All results return in DOGFOOD_* globals so
# `fail()` always prints on stdout and exits the real script. Caller defines
# `fail()` before sourcing.

# shellcheck source=scripts/dogfood/lib/tags.sh
. "${BASH_SOURCE[0]%/*}/tags.sh"
# shellcheck source=scripts/dogfood/lib/prpage.sh
. "${BASH_SOURCE[0]%/*}/prpage.sh"

# GitHub client (required; overridable only by offline falsification stubs).
GH="${GH:-gh}"
REPO="paiml/forjar"
PR_PAGE_LIMIT=200

# Newest reachable release tag -> DOGFOOD_PREV_TAG.
dogfood_prev_tag() {
  local rc=0 tag tags
  tags="$(git tag --list 'v*' --sort=-v:refname --merged HEAD)" || rc=$?
  dogfood_release_tags "$tags"
  tag="${DOGFOOD_RELEASE_TAGS%%$'\n'*}"
  if [ "$rc" -ne 0 ]; then
    fail "git tag --merged HEAD exited ${rc} — the lower bound of the PR window cannot be read, so the window is UNMEASURED"
  fi
  if [ -z "$tag" ]; then
    fail "no vX.Y.Z release tag is reachable from HEAD, so the set of merged PRs has no lower bound — UNMEASURED, and an unbounded window would make this gate vacuous"
  fi
  DOGFOOD_PREV_TAG="$tag"
}

# Commit date of REF in UTC -> DOGFOOD_REF_DATE.
dogfood_ref_date() {
  local rc=0 when
  when="$(TZ=UTC git log -1 --format=%cd --date=format-local:%Y-%m-%dT%H:%M:%SZ "$1")" || rc=$?
  if [ "$rc" -ne 0 ] || [ -z "$when" ]; then
    fail "cannot read the commit date of ${1} (git exit ${rc}), so the PR window has no lower bound — UNMEASURED"
  fi
  DOGFOOD_REF_DATE="$when"
}

dogfood_prev_tag_date() {
  dogfood_ref_date "$DOGFOOD_PREV_TAG"
  DOGFOOD_PREV_TAG_DATE="$DOGFOOD_REF_DATE"
}

# Moment TAG was cut, in UTC -> DOGFOOD_TAG_DATE.
dogfood_tag_date() {
  local rc=0 when
  when="$(TZ=UTC git for-each-ref --format='%(creatordate:format-local:%Y-%m-%dT%H:%M:%SZ)' "refs/tags/$1")" || rc=$?
  if [ "$rc" -ne 0 ] || [ -z "$when" ]; then
    fail "cannot read when ${1} was cut (git for-each-ref exit ${rc}, or no such tag): the release clock has no origin — UNMEASURED"
  fi
  DOGFOOD_TAG_DATE="$when"
}

declare -gA _DOGFOOD_MEMBER_CACHE=()
declare -gA _DF_IS_ROW=()
declare -gA _DF_ALIAS=()
_DOGFOOD_PR_IDX_SRC=""

# MEMBERSHIP (PMAT-1174), stated once: a PR is in (LOWER, UPPER] when its merge
# commit is NOT inside LOWER and IS inside UPPER. The release PR merges a second
# after its tag, so a time read returns it for the NEXT window; inside LOWER it
# is `previous`. Sets DOGFOOD_PR_MEMBER to member | previous | after.
dogfood_pr_member_of() {
  local num="$1" oid="$2" lower="$3" upper="$4" prev_rc=0 arc=0 key="${3}|${4}|${2}"
  if [ -n "${_DOGFOOD_MEMBER_CACHE[$key]+x}" ]; then
    DOGFOOD_PR_MEMBER="${_DOGFOOD_MEMBER_CACHE[$key]}"
    return 0
  fi
  git merge-base --is-ancestor "$oid" "$lower" >/dev/null 2>&1 || prev_rc=$?
  if [ "$prev_rc" -eq 0 ]; then
    DOGFOOD_PR_MEMBER=previous
    _DOGFOOD_MEMBER_CACHE["$key"]=previous
    return 0
  fi
  if [ "$prev_rc" -ne 1 ]; then
    fail "git merge-base --is-ancestor ${oid} ${lower} exited ${prev_rc} for PR #${num}: the commit GitHub names is not in this checkout (run: git fetch origin) — UNMEASURED"
  fi
  git merge-base --is-ancestor "$oid" "$upper" >/dev/null 2>&1 || arc=$?
  case "$arc" in
    0) DOGFOOD_PR_MEMBER=member; _DOGFOOD_MEMBER_CACHE["$key"]=member ;;
    1) DOGFOOD_PR_MEMBER=after; _DOGFOOD_MEMBER_CACHE["$key"]=after ;;
    *) fail "git merge-base --is-ancestor ${oid} ${upper} exited ${arc} for PR #${num}: the commit GitHub names is not in this checkout (run: git fetch origin), so membership of this window is UNMEASURED" ;;
  esac
}

# The PRs GitHub reports as merged into main since LOWER's commit date,
# narrowed to those inside UPPER and not inside LOWER ->
# DOGFOOD_PR_JSON (a JSON array), DOGFOOD_PR_COUNT, DOGFOOD_PR_OUTSIDE,
# DOGFOOD_PR_PREVIOUS.
#
# THE PR SET COMES FROM GITHUB, NOT FROM `git log --merges`. This repository
# squash-merges, and a squash merge leaves one ordinary commit with no second
# parent — so `git log --merges` enumerates nothing and every loop under it
# runs zero times while printing the words of a check that ran. That defect is
# the reason release-check.sh Arm 5 was rewritten (PMAT-178) and the reason
# these gates never re-derive the set locally.
#
# MEMBERSHIP IS ANCESTRY, NEVER A TIME UPPER BOUND. GitHub's `mergedAt` for a
# release's own PR is one second AFTER the commit date of the tag cut on it
# (measured on v1.27.0: 21:46:05Z against 21:46:04Z), so a `merged:<=<tag
# date>` bound would lose exactly the PR that made the release. The time bound
# only limits what is READ (lib/prpage.sh); each PR's merge commit is placed by
# `git merge-base --is-ancestor` — inside LOWER (the previous window, not
# counted), inside UPPER (this window), or neither (merged after UPPER,
# reported and not counted).
dogfood_prs_between() {
  DOGFOOD_WINDOW_UNMEASURED=""
  # PMAT-229: the soft switch is the THIRD ARGUMENT, never an environment
  # variable. An earlier version read `${DOGFOOD_WINDOW_SOFT:-0}`, which any
  # operator could export into their shell and every gate would inherit —
  # a release gate softened from outside is exactly the hole this must not
  # open. An argument cannot be inherited.
  local lower="$1" upper="$2" soft="${3:-}"
  local raw num oid keep_lines="" keep='[]'
  local raw_rc=0 raw_len=0 parsed_rows=0 member_rows=0 keep_rc=0 keep_len=0 json_rc=0 cnt_rc=0
  local -A keep_set=()
  dogfood_pr_fetch "$lower" "$upper" number,mergedAt,mergeCommit,headRefName,headRefOid,title,body
  raw="$DOGFOOD_PR_RAW"
  raw_len="$(printf '%s' "$raw" | jq -r 'if type == "array" then length else error("not an array") end')" || raw_rc=$?
  if [ "$raw_rc" -ne 0 ] || ! [[ "$raw_len" =~ ^[0-9]+$ ]]; then
    fail "cannot read PR window array length for ${lower}..${upper} (jq exit ${raw_rc}) — UNMEASURED"
  fi

  DOGFOOD_PR_OUTSIDE=0
  DOGFOOD_PR_PREVIOUS=0
  # NUL-delimited framing matching _dogfood_pr_index, rejecting control and
  # framing characters (\0, \n, \r, \x1f) in number and mergeCommit.oid so no
  # row can split lines or lose a trailing delimiter and get silently dropped.
  while IFS= read -r -d '' num && IFS= read -r -d '' oid; do
    parsed_rows=$((parsed_rows + 1))
    # An empty number is a PR the window cannot place. Skipping it would
    # drop the PR from the count silently, so it is refused UNMEASURED.
    [ -n "$num" ] || fail "GitHub returned a PR with no number inside the window ${lower}..${upper} — UNMEASURED"
    if [ "$oid" = "-" ] || [ -z "$oid" ]; then
      fail "GitHub reports PR #${num} merged since ${lower} with no merge commit, so whether it is inside this window cannot be decided — UNMEASURED"
    fi
    dogfood_pr_member_of "$num" "$oid" "$lower" "$upper"
    if [ "$DOGFOOD_PR_MEMBER" = previous ]; then
      echo "  #${num} ${oid} is inside ${lower} (the previous release) — not counted" >&2
      DOGFOOD_PR_PREVIOUS=$((DOGFOOD_PR_PREVIOUS + 1))
      continue
    fi
    case "$DOGFOOD_PR_MEMBER" in
      member)
        member_rows=$((member_rows + 1))
        if [ -z "${keep_set[$oid]+x}" ]; then
          keep_set["$oid"]=1
          keep_lines="${keep_lines}${oid}"$'\n'
        fi
        ;;
      after)
        echo "  #${num} ${oid} is outside ${upper} (merged after it) — not counted" >&2
        DOGFOOD_PR_OUTSIDE=$((DOGFOOD_PR_OUTSIDE + 1))
        ;;
      *) fail "dogfood_pr_member_of left DOGFOOD_PR_MEMBER='${DOGFOOD_PR_MEMBER:-}' for PR #${num}: its place in this window is UNMEASURED" ;;
    esac
  done < <(printf '%s' "$raw" | jq -j '
    # Codepoint test, not contains(): jq 1.6 truncates the NUL-escape literal
    # in a program, so a contains() test on it matches every string.
    # Codepoints: 0=NUL 10=LF 13=CR 31=unit separator.
    def has_ctl: any(explode[]; . == 0 or . == 10 or . == 13 or . == 31);
    def clean_num:
      if . == null then ""
      elif (type == "number" or type == "string") then tostring
      else error("PR number has unexpected type")
      end |
      if has_ctl
      then error("PR number carries control or framing character")
      else . end;
    def clean_oid:
      if . == null then ""
      elif type == "string" then .
      else error("PR mergeCommit.oid has unexpected type")
      end |
      if has_ctl
      then error("PR mergeCommit.oid carries control or framing character")
      else . end;
    .[] | if type != "object" then error("PR row is not an object") else . end
        | [(.number | clean_num),
           ((.mergeCommit | if . == null then null elif type == "object" then .oid else error("mergeCommit is not an object") end) | clean_oid)]
        | join("\u0000") + "\u0000"')

  if [ "$parsed_rows" -ne "$raw_len" ]; then
    fail "cannot unpack PR window rows for ${lower}..${upper} (parsed ${parsed_rows} of ${raw_len}) — UNMEASURED"
  fi

  if [ -n "$keep_lines" ]; then
    keep="$(printf '%s' "$keep_lines" | jq -Rsc 'split("\n") | map(select(length > 0))')" || keep_rc=$?
    if [ "$keep_rc" -ne 0 ]; then
      fail "cannot encode kept PR commits for ${lower}..${upper} (jq exit ${keep_rc}) — UNMEASURED"
    fi
    keep_len="$(printf '%s' "$keep" | jq -r 'length')" || keep_rc=$?
    if [ "$keep_rc" -ne 0 ] || ! [[ "$keep_len" =~ ^[0-9]+$ ]] || [ "$keep_len" -ne "${#keep_set[@]}" ]; then
      fail "kept PR commit set length mismatch (${keep_len} of ${#keep_set[@]}) for ${lower}..${upper} — UNMEASURED"
    fi
  fi
  DOGFOOD_PR_JSON="$(printf '%s' "$raw" | jq -c --argjson keep "$keep" '[ .[] | select((.mergeCommit.oid // "-") as $o | $keep | index($o) != null) ]')" || json_rc=$?
  if [ "$json_rc" -ne 0 ]; then
    fail "cannot filter PR window JSON for ${lower}..${upper} (jq exit ${json_rc}) — UNMEASURED"
  fi
  DOGFOOD_PR_COUNT="$(printf '%s' "$DOGFOOD_PR_JSON" | jq -r 'length')" || cnt_rc=$?
  if [ "$cnt_rc" -ne 0 ] || ! [[ "$DOGFOOD_PR_COUNT" =~ ^[0-9]+$ ]]; then
    fail "cannot count PR window entries for ${lower}..${upper} (jq exit ${cnt_rc}) — UNMEASURED"
  fi
  if [ "$DOGFOOD_PR_COUNT" -ne "$member_rows" ]; then
    fail "PR window filter matched ${DOGFOOD_PR_COUNT} of ${member_rows} member row(s) for ${lower}..${upper} — UNMEASURED"
  fi
  _DOGFOOD_PR_IDX_SRC=""
  # An empty window is a fact only when nothing reached UPPER since LOWER.
  # Commits with no merged PR containing them are work that bypassed review
  # (or a window GitHub could not describe), and a gate that said "PASS 0 of
  # 0" over them would be the vacuous pass release-check.sh Arm 5 refuses
  # (PMAT-178); every gate refuses it here for the same reason.
  local crc=0 commits_since
  commits_since="$(git rev-list --count "${lower}..${upper}")" || crc=$?
  if [ "$crc" -ne 0 ] || [ -z "$commits_since" ]; then
    fail "git rev-list --count ${lower}..${upper} exited ${crc}: whether anything landed since ${lower} cannot be read — UNMEASURED"
  fi
  if [ "$DOGFOOD_PR_COUNT" -eq 0 ] && [ "$commits_since" -gt 0 ]; then
    # PMAT-229: THE STATUS LINE MAY RENDER THIS; NO GATE MAY PASS OVER IT.
    #
    # A third argument of `soft` records the refusal instead of taking it,
    # and only `release-goal.sh show` passes it. On a feature branch — which is where
    # an operator reads the cadence — the branch's own commits are in no merged
    # PR, so this fired and `make release-goal` printed no goal at all: not the
    # tag, not the due instant, not the bar. None of those depend on the
    # unmeasured commits; only the merged count does, and it is printed as
    # UNMEASURED. The caller still exits non-zero.
    #
    # scripts/dogfood/tagged.sh never passes it and is unchanged: a release gate
    # that rendered a degraded line would be a gate that passed on an
    # unmeasured window.
    if [ "$soft" = "soft" ]; then
      DOGFOOD_WINDOW_UNMEASURED="${commits_since} commit(s) reached ${upper} since ${lower} and GitHub reports no merged PR containing any of them: work bypassed review, or the window is UNMEASURED"
      return 0
    fi
    fail "${commits_since} commit(s) reached ${upper} since ${lower} and GitHub reports no merged PR containing any of them: work bypassed review, or the window is UNMEASURED — either way this gate cannot pass over it"
  fi
}

# The PRs merged since DOGFOOD_PREV_TAG that are inside HEAD — the window
# gates A and E check.
dogfood_merged_prs() {
  dogfood_prs_between "$DOGFOOD_PREV_TAG" HEAD
}

# The three steps in the only order they work in.
dogfood_load_window() {
  dogfood_prev_tag
  dogfood_prev_tag_date
  dogfood_merged_prs
}

# One field of one PR in the window -> DOGFOOD_FIELD.
#
# $1 is the index, $2 a jq path. Absent or null reads back as the empty string,
# so a caller decides what a missing field means rather than inheriting jq's
# "null".
_dogfood_pr_index() {
  # An empty source is never a cache hit: two empty values must not match.
  [ -n "${_DOGFOOD_PR_IDX_SRC:-}" ] && [ "${_DOGFOOD_PR_IDX_SRC}" = "$DOGFOOD_PR_JSON" ] && return 0
  _DF_NUM=(); _DF_HREF=(); _DF_TITLE=(); _DF_BODY=(); _DF_MOID=(); _DF_HOID=()
  local _n _h _t _b _m _o
  while IFS= read -r -d '' _n && IFS= read -r -d '' _h && IFS= read -r -d '' _t \
     && IFS= read -r -d '' _b && IFS= read -r -d '' _m && IFS= read -r -d '' _o; do
    _DF_NUM+=("$_n"); _DF_HREF+=("$_h"); _DF_TITLE+=("$_t")
    _DF_BODY+=("$_b"); _DF_MOID+=("$_m"); _DF_HOID+=("$_o")
  # A field that carries a NUL byte would shift every later field of its row
  # into the next slot (the framing is NUL). jq refuses it instead: the program
  # stops, the unpacked count falls short of DOGFOOD_PR_COUNT, and the check
  # below reports UNMEASURED. Nothing is read past the refusal.
  done < <(printf '%s' "$DOGFOOD_PR_JSON" | jq -j '
    # Codepoint 0 test: see has_ctl above for why contains() is not used.
    def nonul: if type == "string" and any(explode[]; . == 0)
      then error("a PR field carries a NUL byte") else . end;
    .[] | [((.number // "") | tostring | nonul), ((.headRefName // "") | nonul),
           ((.title // "") | nonul), ((.body // "") | nonul),
           ((.mergeCommit.oid // "") | nonul), ((.headRefOid // "") | nonul)]
        | join("\u0000") + "\u0000"')
  if [ "${#_DF_NUM[@]}" -ne "${DOGFOOD_PR_COUNT:-0}" ]; then
    fail "cannot unpack PR window fields (unpacked ${#_DF_NUM[@]} of ${DOGFOOD_PR_COUNT:-0}) — UNMEASURED"
  fi
  _DOGFOOD_PR_IDX_SRC="$DOGFOOD_PR_JSON"
}

dogfood_pr_field() {
  local rc=0 v
  case "$2" in
    .number|.headRefName|.title|.body|.mergeCommit.oid|.headRefOid)
      _dogfood_pr_index
      case "$2" in
        .number) DOGFOOD_FIELD="${_DF_NUM[$1]:-}" ;;
        .headRefName) DOGFOOD_FIELD="${_DF_HREF[$1]:-}" ;;
        .title) DOGFOOD_FIELD="${_DF_TITLE[$1]:-}" ;;
        .body) DOGFOOD_FIELD="${_DF_BODY[$1]:-}" ;;
        .mergeCommit.oid) DOGFOOD_FIELD="${_DF_MOID[$1]:-}" ;;
        .headRefOid) DOGFOOD_FIELD="${_DF_HOID[$1]:-}" ;;
      esac
      return 0 ;;
  esac
  v="$(printf '%s' "$DOGFOOD_PR_JSON" | jq -r "(.[${1}]${2}) // \"\"")" || rc=$?
  if [ "$rc" -ne 0 ]; then
    fail "cannot read ${2} of PR index ${1} out of the window GitHub returned (jq exit ${rc}) — UNMEASURED"
  fi
  DOGFOOD_FIELD="$v"
}

# The receipt slug of a head branch -> DOGFOOD_SLUG.
#
# Every `/` becomes `-`, which is the rewrite scripts/quorum-gate.sh applies
# when it names `.quorum/<slug>.json` at push time. A gate that spelled the
# slug differently would look for a file nothing writes and report every PR as
# missing its receipt.
dogfood_slug() {
  DOGFOOD_SLUG="${1//\//-}"
}

# ---------------------------------------------------------------------------
# The ticket registry and the ticket(s) a PR names (PMAT-225, forjar#506).
#
# The registry is docs/roadmaps/roadmap.yaml, read ONCE per run and AT HEAD
# by default (a gate reads committed state, never the working tree; see the
# receipts above). scripts/release-goal.sh sets DOGFOOD_ROADMAP_REF=worktree,
# because a status line that ignores the label you just added is not a status.

# Every `- id:` / label pair of the registry -> DOGFOOD_ROW_LABELS (lines of
# "<id> <label>"), and every id -> DOGFOOD_ROW_IDS (one per line).
dogfood_roadmap_rows() {
  local ref="${DOGFOOD_ROADMAP_REF:-HEAD}" rc=0 text
  if [ -n "${DOGFOOD_ROW_IDS_LOADED:-}" ]; then
    return 0
  fi
  if [ "$ref" = "worktree" ]; then
    text="$(cat docs/roadmaps/roadmap.yaml)" || rc=$?
  else
    text="$(git show "${ref}:docs/roadmaps/roadmap.yaml")" || rc=$?
  fi
  if [ "$rc" -ne 0 ]; then
    fail "docs/roadmaps/roadmap.yaml cannot be read at ${ref} (exit ${rc}): the ticket registry is unreadable, so no PR's ticket can be identified — UNMEASURED"
  fi
  # PMAT-<n> and GH-<n> rows both exist (72 GH- rows); an id in a PR's text is
  # still read as PMAT-<n> only (dogfood_ids_in), so a GH- row is reachable by
  # a releases.yaml pr_ticket_aliases entry and never by a stray scan (#1235).
  DOGFOOD_ROW_IDS="$(printf '%s\n' "$text" | sed -n 's/^- id: \(\(PMAT\|GH\)-[0-9][0-9]*\)$/\1/p')"
  # `labels: []` opens a list that the next key closes; `labels:` followed by
  # `  - x` lines is the populated shape. Both are one awk state.
  DOGFOOD_ROW_LABELS="$(printf '%s\n' "$text" | awk '
    /^- id: /       { id = $3; inlist = 0; next }
    /^  labels:/    { inlist = 1; next }
    inlist && /^  - / { print id " " $2; next }
    { inlist = 0 }')"
  # PMAT-236: the STATUS of every row, from the same single read. Gate T
  # reconciles the ledger and the labels and never looked at this, so the
  # roadmap could say a shipped ticket had not started — and did, for sixteen
  # tickets across five releases, with nothing going red.
  DOGFOOD_ROW_STATUSES="$(printf '%s\n' "$text" | awk '
    /^- id: /        { id = $3; next }
    /^  status: /    { if (id != "") { print id " " $2; id = "" } next }')"
  _DF_IS_ROW=()
  _DF_ALIAS=()
  local _rid _rlbl _al
  while IFS= read -r _rid; do
    if [ -n "$_rid" ]; then
      _DF_IS_ROW["$_rid"]=1
    fi
  done <<<"$DOGFOOD_ROW_IDS"
  while IFS=' ' read -r _rid _rlbl; do
    case "$_rlbl" in
      alias:*)
        _al="${_rlbl#alias:}"
        # A bare `alias:` names no alias; an empty subscript aborts bash.
        [ -n "$_al" ] || continue
        if [ -n "${_DF_ALIAS[$_al]:-}" ]; then
          _DF_ALIAS["$_al"]="${_DF_ALIAS[$_al]} $_rid"
        else
          _DF_ALIAS["$_al"]="$_rid"
        fi
        ;;
    esac
  done <<<"$DOGFOOD_ROW_LABELS"
  DOGFOOD_ROW_IDS_LOADED=1
}

# The status of row $1 -> DOGFOOD_ROW_STATUS (empty when the row has none).
dogfood_row_status() {
  local rc=0 hit
  dogfood_roadmap_rows
  # ONE PROCESS. `grep … | head -1` is the same defect one line over: head
  # exits after the first line, grep takes SIGPIPE, and pipefail reports 141 —
  # which is exactly what PMAT-239 is about. awk matches, prints and exits by
  # itself, with nothing to signal.
  hit="$(awk -v id="$1" '$1 == id { print $2; exit }' <<< "$DOGFOOD_ROW_STATUSES")" || rc=$?
  if [ "$rc" -ne 0 ]; then
    fail "awk exited ${rc} reading the status of $1 — UNMEASURED"
  fi
  DOGFOOD_ROW_STATUS="$hit"
}

# Is $1 a roadmap row? Exit 0 or 1 — usable in `if`, never under `$(...)`.
dogfood_is_row() {
  dogfood_roadmap_rows
  [ -n "${1:-}" ] && [ -n "${_DF_IS_ROW[$1]+x}" ]
}

# The labels of row $1 -> DOGFOOD_LABELS (space-separated, possibly empty).
dogfood_row_labels() {
  local rc=0 hits
  dogfood_roadmap_rows
  hits="$(printf '%s\n' "$DOGFOOD_ROW_LABELS" | grep -E "^$1 " | cut -d' ' -f2-)" || rc=$?
  if [ "$rc" -gt 1 ]; then
    fail "grep exited ${rc} reading the labels of $1 — UNMEASURED"
  fi
  DOGFOOD_LABELS="$(printf '%s\n' "$hits" | tr '\n' ' ' | sed 's/ *$//')"
}

# Every row carrying label $1 -> DOGFOOD_ROWS (space-separated, possibly empty).
dogfood_rows_with_label() {
  local rc=0 hits
  dogfood_roadmap_rows
  hits="$(printf '%s\n' "$DOGFOOD_ROW_LABELS" | grep -F -- " $1" | grep -E " $(printf '%s' "$1" | sed 's/[][\\.*^$+?(){}|]/\\&/g')\$" | cut -d' ' -f1)" || rc=$?
  if [ "$rc" -gt 1 ]; then
    fail "grep exited ${rc} looking for rows labelled $1 — UNMEASURED"
  fi
  DOGFOOD_ROWS="$(printf '%s\n' "$hits" | tr '\n' ' ' | sed 's/ *$//')"
}

# Every `PMAT-<n>` in $1, one per line, in order of appearance, with the slash
# shorthand expanded (`PMAT-212/213/214` is three ids — the 1.27.0 release
# commit names its tickets that way, and a plain scan sees one of three) ->
# DOGFOOD_IDS. "None" is a legitimate answer (grep exit 1); grep failing to
# run (>= 2) is UNMEASURED.
dogfood_ids_in() {
  local rest="$1" out="" tok part nums re='PMAT-[0-9]+(/[0-9]+)*'
  local -a parts
  while [[ "$rest" =~ $re ]]; do
    tok="${BASH_REMATCH[0]}"
    rest="${rest#*"$tok"}"
    nums="${tok#PMAT-}"
    IFS='/' read -ra parts <<<"$nums"
    for part in "${parts[@]}"; do
      out="${out}PMAT-${part}"$'\n'
    done
  done
  DOGFOOD_IDS="${out%$'\n'}"
}

# The row $1 resolves to -> DOGFOOD_ROW: $1 itself when it is a row; the one
# row that declares the label `alias:$1` when $1 is not; empty when neither.
dogfood_resolve_id() {
  DOGFOOD_ROW=""
  dogfood_roadmap_rows
  if dogfood_is_row "$1"; then
    DOGFOOD_ROW="$1"
    return 0
  fi
  local owners=""
  [ -n "${1:-}" ] && owners="${_DF_ALIAS[$1]:-}"
  case "$owners" in
    "") ;;
    *" "*) fail "more than one roadmap row declares alias:$1 (${owners}), so the id resolves to no single ticket — a declaration that names two owners names none" ;;
    *) DOGFOOD_ROW="$owners" ;;
  esac
}

# The ticket(s) a PR names, from its head branch $1, title $2 and body $3 ->
#   DOGFOOD_TICKET   the receipt address gate A reads: the FIRST id in the
#                    branch, then the title, then the body, resolved; empty when
#                    the PR names no id at all, or its first id is stray
#   DOGFOOD_TICKETS  every resolved id in the branch and title, in order of
#                    first appearance (the release a PR ships in is every ticket
#                    it names); when branch and title name none, the body's first
#   DOGFOOD_STRAY_IDS every id in the branch and title that resolves to nothing
#
# Cheapest and most deliberate source first, as gate A has always read it.
dogfood_pr_tickets() {
  local id first=""
  DOGFOOD_TICKET=""
  DOGFOOD_TICKETS=""
  DOGFOOD_STRAY_IDS=""
  dogfood_ids_in "$1
$2"
  for id in $DOGFOOD_IDS; do
    [ -z "$first" ] && first="$id"
    dogfood_take_id "$id"
  done
  if [ -z "$first" ]; then
    dogfood_ids_in "$3"
    for id in $DOGFOOD_IDS; do
      first="$id"
      dogfood_take_id "$id"
      break
    done
  fi
  if [ -n "$first" ]; then
    dogfood_resolve_id "$first"
    DOGFOOD_TICKET="$DOGFOOD_ROW"
  fi
}

# Classify one id into DOGFOOD_TICKETS or DOGFOOD_STRAY_IDS, once.
dogfood_take_id() {
  dogfood_resolve_id "$1"
  if [ -n "$DOGFOOD_ROW" ]; then
    case " $DOGFOOD_TICKETS " in
      *" $DOGFOOD_ROW "*) ;;
      *) DOGFOOD_TICKETS="${DOGFOOD_TICKETS:+$DOGFOOD_TICKETS }$DOGFOOD_ROW" ;;
    esac
  else
    case " $DOGFOOD_STRAY_IDS " in
      *" $1 "*) ;;
      *) DOGFOOD_STRAY_IDS="${DOGFOOD_STRAY_IDS:+$DOGFOOD_STRAY_IDS }$1" ;;
    esac
  fi
}

# The ticket census of the window in DOGFOOD_PR_JSON -> DOGFOOD_WINDOW_TICKETS
# (space-separated, version-sorted, unique), DOGFOOD_WINDOW_STRAYS ("#<pr>:<id>,
# <id>" per PR naming an id that resolves to no row), DOGFOOD_WINDOW_UNTICKETED
# ("#<pr>" per PR naming no row at all). Every PR's ids go through
# `dogfood_pr_tickets`, the one rule. An empty census is a legitimate answer:
# `awk NF` selects the non-empty lines and, unlike `grep -v '^$'`, exits 0 when
# there are none — a grep exit 1 under pipefail inside this assignment would
# kill the caller with no verdict line (measured on the v1.25.1 window, which
# names no ticket at all).
dogfood_window_tickets() {
  local i=0 num href title body oid all="" strays="" none=""
  while [ "$i" -lt "$DOGFOOD_PR_COUNT" ]; do
    dogfood_pr_field "$i" ".number"; num="$DOGFOOD_FIELD"
    dogfood_pr_field "$i" ".headRefName"; href="$DOGFOOD_FIELD"
    dogfood_pr_field "$i" ".title"; title="$DOGFOOD_FIELD"
    dogfood_pr_field "$i" ".body"; body="$DOGFOOD_FIELD"
    dogfood_pr_field "$i" ".mergeCommit.oid"; oid="$DOGFOOD_FIELD"
    dogfood_pr_tickets "$href" "$title" "$body"
    if [ -z "$DOGFOOD_TICKETS" ] && [ -z "$DOGFOOD_STRAY_IDS" ] && declare -F dogfood_pr_alias_row >/dev/null 2>&1; then
      dogfood_pr_alias_row "$num" "$oid"
      DOGFOOD_TICKETS="$DOGFOOD_ALIAS_ROW"
    fi
    all="$all $DOGFOOD_TICKETS"
    [ -z "$DOGFOOD_STRAY_IDS" ] || strays="$strays #${num}:${DOGFOOD_STRAY_IDS// /,}"
    [ -n "$DOGFOOD_TICKETS" ] || none="$none #${num}"
    i=$((i + 1))
  done
  # shellcheck disable=SC2086
  DOGFOOD_WINDOW_TICKETS="$(printf '%s\n' $all | awk 'NF' | sort -u -V | tr '\n' ' ' | sed 's/ *$//')"
  DOGFOOD_WINDOW_STRAYS="${strays# }"
  DOGFOOD_WINDOW_UNTICKETED="${none# }"
}
