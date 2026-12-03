#!/bin/sh
# gate-verdict-collect.sh -- the collect step of .github/workflows/gate-verdict.yml (GATE-TRUTH-001 A, C22).
# Writes the state the verdict step reads into $RUNNER_TEMP/state: WAIT (CI or PR Gate not finished),
# DECIDE (results collected), or UNMEASURED (a read gap: no base, an unreadable diff).
# env: RUNNER_TEMP, REPO, SHA, BASE_REF (the event's base, may be empty); gh and git on PATH; cwd is the checkout.
HERE=$(cd "$(dirname "$0")" && pwd)
T=$RUNNER_TEMP
# the newest CI and PR Gate run on this head commit, pull_request event only, one row per workflow:
# name, run id, check suite id, status, conclusion, run attempt
api_ok=1
gh api "repos/$REPO/actions/runs?head_sha=$SHA&event=pull_request&per_page=100" \
  -q '.workflow_runs[] | select(.name == "CI" or .name == "PR Gate") | "\(.name)\t\(.id)\t\(.check_suite_id)\t\(.status)\t\(.conclusion // "none")\t\(.run_attempt)"' \
  > "$T/runs.all" || api_ok=0
awk -F'\t' '!seen[$1]++' "$T/runs.all" > "$T/runs.txt" 2>/dev/null || : > "$T/runs.txt"
# both workflows must have a completed run on this commit before anything is decided
if [ "$api_ok" = 1 ] && ! awk -F'\t' '($1 == "CI" || $1 == "PR Gate") && $4 == "completed" { n++ } END { exit n == 2 ? 0 : 1 }' "$T/runs.txt"; then
  echo "GATE-VERDICT: waiting (CI and PR Gate not both completed on $SHA)"
  echo WAIT > "$T/state"
  exit 0
fi
# check runs of exactly those two suites: other PR workflows (bench, proofs) neither hold up nor count
: > "$T/results.txt"
: > "$T/runs-verdict.txt"
if [ "$api_ok" = 1 ]; then
  # every check run on the head commit: suite id, name, status, conclusion (one read, filtered below)
  gh api --paginate "repos/$REPO/commits/$SHA/check-runs?per_page=100" \
    -q '.check_runs[] | "\(.check_suite.id)\t\(.name)\t\(.status)\t\(.conclusion // "none")"' > "$T/checks.tsv" || api_ok=0
fi
if [ "$api_ok" = 1 ]; then
  # results: name=conclusion for the check runs of those two suites (pending until completed)
  awk -F'\t' 'NR == FNR { suite[$3] = 1; next } ($1 in suite) && $2 != "verdict" { print $2 "=" ($3 == "completed" ? $4 : "pending") }' \
    "$T/runs.txt" "$T/checks.tsv" > "$T/results.txt"
  # runs: name, run conclusion, counted check runs of that suite (skipped and neutral are not counted)
  awk -F'\t' 'NR == FNR { name[$3] = $1; concl[$3] = $5; next }
    ($1 in name) && $2 != "verdict" && $4 != "skipped" && $4 != "neutral" { cnt[$1]++ }
    END { for (s in name) printf "%s\t%s\t%d\n", name[s], concl[s], cnt[s] + 0 }' \
    "$T/runs.txt" "$T/checks.tsv" > "$T/runs-verdict.txt"
fi
if [ "$api_ok" = 1 ] && grep -q '=pending$' "$T/results.txt"; then
  echo "GATE-VERDICT: waiting (a check run of CI or PR Gate is still pending on $SHA)"
  echo WAIT > "$T/state"
  exit 0
fi
# a read gap is not a measured fault: a failed run or check-run read is UNMEASURED, never INFRA (C22)
if [ "$api_ok" = 0 ]; then
  echo "GATE-VERDICT: UNMEASURED, the workflow-run or check-run read failed on $SHA"
  echo UNMEASURED > "$T/state"
  exit 0
fi
echo DECIDE > "$T/state"
# failed-step logs of the finished CI and PR Gate runs that did not succeed; a log that cannot be read is UNMEASURED (C22)
: > "$T/failed.log"
logs_ok=1
for id in $(awk -F'\t' '$5 != "success" { print $2 }' "$T/runs.txt"); do
  gh run view "$id" --repo "$REPO" --log-failed >> "$T/failed.log" 2>/dev/null || logs_ok=0
done
if [ "$logs_ok" = 0 ]; then
  echo "GATE-VERDICT: UNMEASURED, a failed-step log could not be read on $SHA"
  echo UNMEASURED > "$T/state"
  exit 0
fi
# the PR's base branch (C22): from the event, else from the commit's pull request, else the default branch.
BASE_REF=$(sh "$HERE/gate-verdict-base.sh" "$BASE_REF" "$SHA" "$REPO" 2>"$T/base.err") || BASE_REF=""
git cat-file -e "$SHA^{commit}" 2>/dev/null || git fetch --no-tags origin "$SHA" 2>/dev/null || true
if [ -z "$BASE_REF" ] || ! git diff --name-only "origin/${BASE_REF}...$SHA" > "$T/changed.txt" 2>/dev/null; then
  # a read gap is UNMEASURED with its reason, never INFRA (C22); the verdict step posts it as error
  : > "$T/changed.txt"
  echo UNMEASURED > "$T/state"
  echo "GATE-VERDICT: UNMEASURED, changed paths unreadable (base '${BASE_REF}', $SHA): $(head -n 1 "$T/base.err" 2>/dev/null)"
fi
