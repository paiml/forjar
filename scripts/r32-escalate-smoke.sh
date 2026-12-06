#!/usr/bin/env bash
# forjar#1744 (R32 FS-0411-LR, spec row 5): a failed clean-room smoke leaves
# the build-<sha> pre-release unpromoted and appends one line to ESCALATIONS.md.
# A passing smoke writes nothing. Usage: r32-escalate-smoke.sh <tag> <pass|fail> <escalations-file>
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: r32-escalate-smoke.sh <tag> <pass|fail> <escalations-file>" >&2
  exit 2
fi

tag="$1"
result="$2"
log="$3"

case "$result" in
  pass) exit 0 ;;
  fail)
    printf '%s smoke failed: %s stays pre-release (unpromoted)\n' "$(date -u +%Y-%m-%dT%H:%MZ)" "$tag" >> "$log"
    exit 0
    ;;
  *)
    echo "unknown smoke result: $result" >&2
    exit 2
    ;;
esac
