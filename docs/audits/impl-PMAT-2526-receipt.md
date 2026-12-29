# Implementation receipt — PMAT-2526 — no new function below grade A

verdict: PASS for the check described here; the count itself (805, limit 651) goes down in pull requests of its own.

## Identity

- ticket PMAT-2526 (forjar#2526); kind: code. Written on 2026-12-28, before the merge.

## What changed

- `scripts/ratchets/new-below-a.sh BASE` grades two trees with the same pmat and names the functions that are below A now and were not at the base. Functions of one name in one file are compared as a group, and of one signature where the name is there more than once; the header of the script says how. One below A in the place of an old one below A passes.
- The job `grades` runs it on every pull request that touches code. `gate` does not need it, as with `dogfood-guards`: a red one stops a merge only by the rule that every check is green.
- Not seen, here and in the count of CB-200: files that pmat does not list, which are those under `tests/` and names such as `check_test.rs`.

## Measured

pmat 3.76.0, x86_64 Linux.

- Between `fb209ec3a~8` and `3ae98eb8` it names seven functions, all from 1.39.0: 799 at the base, 805 now.
- Eleven tests pass. With `select(.low | not)` in the `lows` of the script, nine fail.

## Review before the merge

Seven rounds with three lanes each. They found that a repaired function hid a new one of the same name in another file (two lanes), that an answer without grades passed (one lane), and in rounds two and three that namesakes in one file could hide each other. In rounds four and five one lane found that one old function could pay for two, changed in place and copied elsewhere; one that is in its place no longer counts as moved. Round six found that this called a moved function new when a good one stands in the old place, and that a signature did not tell namesakes apart. Each has a test now. Round seven (three lanes) found one false refusal that stays, and the header names it: a function moves to the place that a namesake below A left for a third file, and that namesake is called new. A total that rises fails as well; no input is known that reaches that line.

IMPL-PMAT-2526-RECEIPT-END
