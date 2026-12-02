#!/bin/sh
# gate-verdict.sh -- GATE-TRUTH-001 A (ORDER 143). Prints exactly one verdict on stdout:
#   PASS    every counted job succeeded (at least one). `skipped` and `neutral` jobs are
#           not counted, so they never turn a green PR into INFRA
#   DEFECT  a counted job failed and LOG names file:line for a path in CHANGED (the PR diff)
#   INFRA   anything else: a cancelled or missing job, no counted job, or a failure with no located cause
# usage: gate-verdict.sh RESULTS LOG CHANGED
#   RESULTS  lines `job=result`, the needs.<job>.result values
#   LOG      the failed-step log of this run
#   CHANGED  the PR's changed paths, one per line
# exit: 0 PASS, 1 DEFECT, 2 INFRA, 3 usage. Diagnostics stay off stdout.
if [ "$#" -ne 3 ] || [ ! -f "$1" ] || [ ! -f "$2" ] || [ ! -f "$3" ]; then
  echo "usage: gate-verdict.sh RESULTS LOG CHANGED" >&2
  exit 3
fi
results=$1
log=$2
changed=$3
total=0
ok=0
failed=0
while IFS='=' read -r job res; do
  [ -n "$job" ] || continue
  # an if:-gated job that did not run (skipped) or a neutral job is not a needed result; neither is a defect
  [ "$res" = skipped ] && continue
  [ "$res" = neutral ] && continue
  total=$((total + 1))
  case $res in
    success) ok=$((ok + 1)) ;;
    failure) failed=$((failed + 1)) ;;
  esac
done < "$results"

if [ "$total" -gt 0 ] && [ "$ok" -eq "$total" ]; then
  echo PASS
  exit 0
fi

# a located cause: `<changed path>:<digit>` in the log, with the path starting a token
if [ "$failed" -gt 0 ] && awk '
  NR == FNR { if ($0 != "") c[++n] = $0; next }
  {
    for (i = 1; i <= n; i++) {
      p = index($0, c[i] ":")
      if (p == 0) continue
      prev = (p == 1) ? " " : substr($0, p - 1, 1)
      if (prev ~ /[^A-Za-z0-9_\/.-]/ && substr($0, p + length(c[i]) + 1, 1) ~ /[0-9]/) found = 1
    }
  }
  END { exit found ? 0 : 1 }' "$changed" "$log"; then
  echo DEFECT
  exit 1
fi

echo INFRA
exit 2
