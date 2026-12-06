#!/usr/bin/env bash
# R32 spec row 4 (docs/specifications/r32-continuous-binary-release.md):
# a red main produces no tag and no release. Reads one "name conclusion" line
# per check run on the commit from stdin. Allows the build only when there is
# at least one check run and every one is success, skipped or neutral.
# A null conclusion (still running) or any other value refuses.
set -euo pipefail

count=0
refused=0
while read -r name conclusion || [ -n "${name:-}" ]; do
  [ -z "${name:-}" ] && continue
  count=$((count + 1))
  case "${conclusion:-null}" in
    success | skipped | neutral) ;;
    *)
      echo "refuse: check '$name' is '${conclusion:-null}'" >&2
      refused=1
      ;;
  esac
done

if [ "$count" -eq 0 ]; then
  echo "refuse: no check runs on this commit" >&2
  exit 1
fi
if [ "$refused" -ne 0 ]; then
  exit 1
fi
echo "allow: $count check runs green"
