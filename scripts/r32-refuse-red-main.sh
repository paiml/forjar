#!/usr/bin/env bash
# R32 spec row 4 (docs/specifications/r32-continuous-binary-release.md):
# a red main produces no tag and no release. Reads one line per check run on
# the commit from stdin, formatted "<name> <conclusion>". The conclusion is the
# LAST space-separated field, so check names may contain spaces ("CI / build").
# Allows the build only when at least one check is `success` and every check is
# success, skipped or neutral. Refuses on: no check runs, no `success` at all
# (an all-skipped commit is not proof of green), an empty or missing name, a
# null or empty conclusion (still running, or a malformed trailing space), or any
# other conclusion (failure, cancelled, stale, startup_failure, ...).
#
# Arguments: none (judge stdin), or exactly `--self-test`, which runs the known
# good and known bad inputs through the same judge and fails if any disagrees.
# Any other argument refuses with exit 2; nothing is silently ignored.
set -euo pipefail

# judge: reads check lines on stdin, returns 0 only for an allowed build.
judge() {
  local count=0 successes=0 refused=0 line name conclusion
  # IFS= and no -r trimming: a trailing space is kept, so an empty conclusion is visible.
  while IFS= read -r line || [ -n "$line" ]; do
    # A whitespace-only line carries no check run.
    [ -z "${line//[[:space:]]/}" ] && continue
    count=$((count + 1))
    if [[ "$line" == *" "* ]]; then
      name="${line% *}"
      conclusion="${line##* }"
    else
      name="$line"
      conclusion="null"
    fi
    if [ -z "${name//[[:space:]]/}" ]; then
      echo "refuse: a check line has no name (conclusion '${conclusion}')" >&2
      refused=1
      continue
    fi
    case "$conclusion" in
      success)
        successes=$((successes + 1))
        ;;
      skipped | neutral) ;;
      *)
        echo "refuse: check '$name' is '${conclusion:-<empty>}'" >&2
        refused=1
        ;;
    esac
  done
  if [ "$count" -eq 0 ]; then
    echo "refuse: no check runs on this commit" >&2
    return 1
  fi
  if [ "$successes" -eq 0 ]; then
    echo "refuse: no check succeeded; skipped or neutral alone is not proof of green" >&2
    return 1
  fi
  if [ "$refused" -ne 0 ]; then
    return 1
  fi
  echo "allow: $count check runs green ($successes success)"
  return 0
}

# self_test: known good inputs must allow, known bad inputs must refuse.
self_test() {
  local failures=0 total=0
  check_case() {
    local got
    total=$((total + 1))
    if printf '%b' "$1" | judge >/dev/null 2>&1; then
      got=0
    else
      got=1
    fi
    if [ "$got" -ne "$2" ]; then
      echo "self-test FAIL: input [$1] expected exit $2 got $got" >&2
      failures=$((failures + 1))
    fi
  }
  check_case 'ci success\nlint skipped\n' 0
  check_case 'CI / build success\nCI / test (linux) success\n' 0
  check_case 'ci failure\n' 1
  check_case 'ci success\nproofs null\n' 1
  check_case ' success\nci success\n' 1
  check_case 'ci success\ndeploy success \n' 1
  check_case 'a skipped\nb neutral\n' 1
  check_case 'ci success\nlint stale\n' 1
  check_case 'success\n' 1
  check_case '' 1
  if [ "$failures" -ne 0 ]; then
    echo "self-test: $failures of $total cases disagree" >&2
    return 1
  fi
  echo "self-test: $total cases ok"
  return 0
}

if [ "$#" -eq 0 ]; then
  judge
  exit $?
fi
if [ "$#" -eq 1 ] && [ "$1" = "--self-test" ]; then
  self_test
  exit $?
fi
echo "refuse: unknown argument(s); accepted: none, or --self-test" >&2
exit 2
