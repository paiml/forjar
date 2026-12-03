#!/bin/sh
# ORDER 146: PR checks in lint.yml, ci.yml and audit.yml run on the general pool (tier2); clean-room is kept
# for release, tag, publish and sign jobs. Fails red on any violation.
#   1. Every runs-on / runner value in a PR-triggered workflow is evaluated: a clean-room arm is
#      allowed only when guarded by `github.event_name != 'pull_request' && fromJSON(...)`.
#      No job is exempt by name; expression arms are not exempt.
#      A PR trigger is `pull_request` or `pull_request_target`, as a block key, inline (`on: pull_request`)
#      or in a flow list (`on: [pull_request]`). A runs-on block list may span several lines.
#   2. The sovereign-ci caller in ci.yml keeps the pinned clean-room literal for
#      every event: its provenance job and docker lint need clean-room (see ci.yml).
#   3. Release jobs keep clean-room by name (build-binaries: every runner line).
# Usage: ci-pr-runner-routing.sh [workflows-dir]   (default .github/workflows)
#        ci-pr-runner-routing.sh --selftest        (runs every fixture in tests/fixtures/ci-routing/)
set -eu

if [ "${1:-}" = --selftest ]; then
  root="$(cd "$(dirname "$0")" && pwd)/fixtures/ci-routing"
  st=0
  for d in "$root"/*/; do
    name=$(basename "$d")
    case "$name" in
      good | good-multiline | good-job-if-nonpr) want=PASS ;;
      bad-release-noclean) want="FAIL release-keeps-clean-room" ;;
      bad-pr-clean | bad-expr-clean | pr-on-inline | pr-on-flow | pr-target | multiline-clean) want="FAIL pr-clean-room" ;;
      bad-pr-same-indent-list | bad-pr-comment-runs-on | bad-pr-block-list-trigger) want="FAIL pr-clean-room" ;;
      bad-pr-target-guard-arm | bad-pr-target-job-if | bad-job-if-or) want="FAIL pr-clean-room" ;;
      *) echo "SELFTEST $name: unknown fixture (add it to the case list)"; st=1; continue ;;
    esac
    rc=0
    out=$(sh "$0" "$d" 2>&1) || rc=$?
    nfail=$(printf '%s\n' "$out" | grep -c '^FAIL ' || true)
    if [ "$want" = PASS ]; then
      if [ "$rc" -ne 0 ]; then echo "SELFTEST $name: want PASS, got exit $rc"; echo "$out"; st=1; fi
    else
      case "$out" in
        *"$want"*) ;;
        *) echo "SELFTEST $name: want '$want'"; echo "$out"; st=1 ;;
      esac
      # each bad fixture must fail ONLY on its own rule: exactly one FAIL line, and it is the expected one
      if [ "$rc" -eq 0 ] || [ "$nfail" -ne 1 ]; then
        echo "SELFTEST $name: want exactly one FAIL ($want), got exit $rc with $nfail FAIL line(s)"; st=1
      fi
    fi
    echo "selftest ok: $name ($want)" >&2
  done
  [ "$st" -eq 0 ] && echo "PASS ci-pr-runner-routing selftest"
  exit "$st"
fi

W="${1:-.github/workflows}"
fail=0

# A workflow is PR-triggered when `pull_request` or `pull_request_target` appears in its on: key
# (inline or flow list) or as a block key under on:.
is_pr_triggered() {
  grep -Eq '^on:.*(pull_request|pull_request_target)' "$1" && return 0
  grep -Eq '^  (pull_request|pull_request_target):' "$1" && return 0
  grep -Eq '^  - *(pull_request|pull_request_target)([[:space:]]|$)' "$1"
}

# A workflow that runs on pull_request_target: there `github.event_name != 'pull_request'` is TRUE on PR
# runs, so neither the guard arm nor a job-level if: of that form is an exemption.
is_pr_target() {
  grep -Eq '^on:.*pull_request_target' "$1" && return 0
  grep -Eq '^  pull_request_target:' "$1" && return 0
  grep -Eq '^  - *pull_request_target([[:space:]]|$)' "$1"
}

# Strip the one allowed guarded arm, then look for clean-room in what is left.
guard='github.event_name != .pull_request. && fromJSON\\([^)]*\\)'
for f in "$W"/*.yml; do
  is_pr_triggered "$f" || continue
  prt=0
  is_pr_target "$f" && prt=1
  bad=$(awk -v g="$guard" -v prt="$prt" '
    function indent(s) { match(s, /[^ ]/); return RSTART - 1 }
    # drop a trailing YAML comment from one line
    function strip(s) { sub(/[[:space:]]+#.*$/, "", s); return s }
    # judge one logical runs-on value (a single line, or a line plus its block list)
    function emit(   t) {
      t = ro
      if (!prt) gsub(g, "", t)
      if (t ~ /clean-room/) { nh++; hits[nh] = rostart ": " job ": " ro; hjob[nh] = job }
      inro = 0; ro = ""
    }
    /^jobs:/ { injobs = 1; next }
    /^[[:space:]]*#/ { next }
    # list items at the same indent as runs-on: belong to it
    inro && /^[[:space:]]*-[[:space:]]/ && indent($0) >= roind { ro = ro " " strip($0); next }
    inro { emit() }
    injobs && /^  [A-Za-z0-9_-]+:$/ { job = $1; sub(/:$/, "", job) }
    # a job whose own if: is exactly the non-PR guard never runs on a PR: exempt (never in pull_request_target)
    injobs && !prt && /^    if:[[:space:]]*github\.event_name != .pull_request.[[:space:]]*(#.*)?$/ { exempt[job] = 1 }
    /(runs-on|runner):/ {
      rostart = NR
      ro = strip($0)
      if ($0 ~ /(runs-on|runner):[[:space:]]*(#.*)?$/) { inro = 1; roind = indent($0); next }
      emit()
    }
    END {
      if (inro) emit()
      for (i = 1; i <= nh; i++) if (!exempt[hjob[i]]) print hits[i]
    }
  ' "$f")
  if [ -n "$bad" ]; then
    echo "FAIL pr-clean-room $f"
    echo "$bad"
    fail=1
  fi
done

ci="$W/ci.yml"
rl=$(grep -n '^ *runs_on:' "$ci" | head -n 1 || true)
case "$rl" in
  *"runs_on: '[\"self-hosted\",\"clean-room\",\"X64\"]'"*) ;;
  *) echo "FAIL caller-runs_on $ci: want the pinned clean-room literal (provenance + docker lint); got: $rl"; fail=1 ;;
esac

# job minimum of clean-room runner lines (comments excluded)
rel="$W/release.yml"
for jm in verify:1 create-release:1 build-binaries:4 checksums:1 dist-artifacts:1 publish-release:1; do
  j=${jm%%:*}; min=${jm##*:}
  n=$(awk -v j="$j" '
    /^jobs:/ { injobs = 1; next }
    injobs && /^  [A-Za-z0-9_-]+:$/ { job = $1; sub(/:$/, "", job) }
    /^[[:space:]]*#/ { next }
    job == j && /runs-on:|runner:/ && /clean-room/ { c++ }
    END { print c + 0 }
  ' "$rel")
  if [ "$n" -lt "$min" ]; then
    echo "FAIL release-keeps-clean-room $rel: job $j has $n clean-room runner lines, need $min"
    fail=1
  fi
done

if [ "$fail" -eq 0 ]; then
  echo "PASS ci-pr-runner-routing"
fi
exit "$fail"
