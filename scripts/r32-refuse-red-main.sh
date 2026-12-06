#!/usr/bin/env bash
# R32 spec row 4 (docs/specifications/r32-continuous-binary-release.md):
# a red main produces no tag and no release. Reads one line per check run on
# the commit from stdin, formatted "<name> <conclusion>". The conclusion is the
# LAST space-separated field, so check names may contain spaces ("CI / build").
# Allows the build only when at least one check is `success` and every check is
# success, skipped or neutral. Refuses on: no check runs, no `success` at all
# (an all-skipped commit is not proof of green), a null or empty conclusion
# (still running, or a malformed trailing space), or any other conclusion.
# Takes no arguments: anything passed is refused, never silently ignored.
set -euo pipefail

if [ "$#" -ne 0 ]; then
  echo "refuse: this guard takes no arguments (got $#)" >&2
  exit 2
fi

count=0
successes=0
refused=0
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
  exit 1
fi
if [ "$successes" -eq 0 ]; then
  echo "refuse: no check succeeded; skipped or neutral alone is not proof of green" >&2
  exit 1
fi
if [ "$refused" -ne 0 ]; then
  exit 1
fi
echo "allow: $count check runs green ($successes success)"
