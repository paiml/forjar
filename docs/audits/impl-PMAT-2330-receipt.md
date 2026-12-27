# Implementation receipt — PMAT-2330 — budget_remove_dirs removes named clones

verdict: FAIL as merged in #2476, repaired by #2479 before a release.

## Identity

- ticket PMAT-2330 (forjar#2330); pull request #2476 (`c86289cd`); kind: code. Written on 2026-12-27, after the merge.

## Falsifier

- As merged, the change could remove a clone that held unpushed work or was in use. The review of #2477 found it after the merge; the cases and their tests are in `impl-PMAT-2478-receipt.md`.
- Checks on the pull request: 14 passed, 11 skipped. Every workflow run on the merged commit: success, so CI did not see the defects.

## Not measured

- No comment or review was on the pull request when it was merged, and no quorum record exists for it.

IMPL-PMAT-2330-RECEIPT-END
