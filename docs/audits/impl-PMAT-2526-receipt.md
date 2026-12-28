# Implementation receipt — PMAT-2526 — no new function below grade A

verdict: PASS for the check described here; the count itself (805, limit 651) goes down in pull requests of its own.

## Identity

- ticket PMAT-2526 (forjar#2526); kind: code. Written on 2026-12-28, before the merge.

## What changed

- `scripts/ratchets/new-below-a.sh BASE` grades two trees with the same pmat and names each function that is below A now and was not at the base.
- The job `grades` runs it on every pull request that touches code. `gate` does not need it, as with `dogfood-guards`: a red one stops a merge only by the rule that every check is green.
- Not seen, here and in the count of CB-200: files that pmat does not list, which are those under `tests/` and names such as `check_test.rs`.

## Measured

pmat 3.76.0, x86_64 Linux.

- Between `fb209ec3a~8` and `3ae98eb8` it names seven functions, all from 1.39.0: 799 at the base, 805 now.
- Seven tests pass. With `comm -23` in place of the first `comm -13`, the six that compare two lists fail.

## Review before the merge

Two review lanes found that a repaired function hid a new one of the same name in another file, and that an answer without grades passed. A second round found the same hole between two functions of one name in one file. Each has a test now.

IMPL-PMAT-2526-RECEIPT-END
