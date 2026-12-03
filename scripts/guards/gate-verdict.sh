#!/bin/sh
# gate-verdict.sh -- GATE-TRUTH-001 A (ORDER 143). Prints exactly one verdict on stdout:
#   PASS    every counted job succeeded (at least one). `skipped` and `neutral` jobs are
#           not counted, so they never turn a green PR into INFRA
#   DEFECT  a counted job failed and LOG names file:line for a path in CHANGED (the PR diff)
#   INFRA   anything else: a cancelled or missing job, no counted job, or a failure with no located cause
# usage: gate-verdict.sh RESULTS LOG CHANGED RUNS
#   RESULTS  lines `job=result`, the needs.<job>.result values; a job name may itself contain `=`
#            (the result is what follows the LAST `=`); the last line may lack its newline
#   LOG      the failed-step log of this run; ANSI colour codes are stripped before the scan
#   CHANGED  the PR's changed paths, one per line
#   RUNS     one line per suite run (CI, PR Gate): `name<TAB>run conclusion<TAB>counted check runs`.
#            PASS needs both rows conclusion=success and counted>=1 (a suite with no check runs is not green)
# exit: 0 PASS, 1 DEFECT, 2 INFRA, 3 usage. Diagnostics stay off stdout.
if [ "$#" -ne 4 ] || [ ! -f "$1" ] || [ ! -f "$2" ] || [ ! -f "$3" ] || [ ! -f "$4" ]; then
  echo "usage: gate-verdict.sh RESULTS LOG CHANGED RUNS" >&2
  exit 3
fi
results=$1
log=$2
changed=$3
runs=$4
total=0
ok=0
failed=0
# `|| [ -n "$line" ]` keeps a final line that has no trailing newline
while IFS= read -r line || [ -n "$line" ]; do
  job=${line%=*}
  res=${line##*=}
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

# both suites: the run itself concluded success, and each had at least one counted check run
runs_total=$(awk -F'\t' 'NF { n++ } END { print n + 0 }' "$runs")
runs_ok=$(awk -F'\t' '$2 == "success" && $3 + 0 >= 1 { n++ } END { print n + 0 }' "$runs")

if [ "$total" -gt 0 ] && [ "$ok" -eq "$total" ] && [ "$runs_total" -eq 2 ] && [ "$runs_ok" -eq 2 ]; then
  echo PASS
  exit 0
fi

# a located cause: `<changed path>:<digit>` in the log, with the path starting a token.
# every occurrence of `<path>:` on a line is checked, not only the first one
if [ "$failed" -gt 0 ] && awk '
  FILENAME == ARGV[1] { if ($0 != "") c[++n] = $0; next }
  {
    gsub(/\033\[[0-9;]*[A-Za-z]/, "")
    for (i = 1; i <= n; i++) {
      s = $0; base = 0
      while ((p = index(s, c[i] ":")) > 0) {
        at = base + p
        prev = (at == 1) ? " " : substr($0, at - 1, 1)
        if (prev ~ /[^A-Za-z0-9_\/.-]/ && substr($0, at + length(c[i]) + 1, 1) ~ /[0-9]/) found = 1
        base = at
        s = substr($0, at + 1)
      }
    }
  }
  END { exit found ? 0 : 1 }' "$changed" "$log"; then
  echo DEFECT
  exit 1
fi

echo INFRA
exit 2
