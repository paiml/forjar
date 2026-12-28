# Implementation receipt — PMAT-2526 — no new function below grade A

verdict: PASS for the check described here; the count itself (805, limit 651) goes down in pull requests of its own.

## Identity

- ticket PMAT-2526 (forjar#2526); kind: code. Written on 2026-12-28, before the merge.

## What changed

- `scripts/ratchets/new-below-a.sh BASE` grades two trees with the same pmat and names each function that is below A now and was not at the base.
- The job `grades` runs it on every pull request that touches code. Like `dogfood-guards` it is not in the `needs` of `gate`; a red one stops the merge by the rule that every check is green.

## Measured

pmat 3.76.0, x86_64 Linux.

- Between `fb209ec3a~8` and `3ae98eb8` it names seven functions, all from 1.39.0: 799 at the base, 805 now.
- The five tests in `falsification_no_new_function_below_grade_a.rs` pass. With `comm -23` in place of `comm -13`, the three that expect a refusal fail.

IMPL-PMAT-2526-RECEIPT-END
