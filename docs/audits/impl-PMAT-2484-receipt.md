# Implementation receipt — PMAT-2484 — bashrs 8.2.0, taken back

verdict: REVERTED: #2474 was merged and then taken back by #2481 for 1.38.0.

## Identity

- ticket PMAT-2484 (forjar#2484), opened after the merge of #2474 (`4b68c4b2`); kind: code. The ticket stays open for the return of bashrs 8. Written on 2026-12-27, after the merge.

## Falsifier

- #2474 compared `validate` on 224 example and cookbook configs and found no difference. That was too narrow: the review of #2477 ran 228 real recipes; 14 are refused with 8.2.0 and 12 with forjar 1.37.0.
- `Cargo.lock` names bashrs 7.4.2.

## Not measured

- No comment or review was on the pull request when it was merged, and no quorum record exists for it.

IMPL-PMAT-2484-RECEIPT-END
