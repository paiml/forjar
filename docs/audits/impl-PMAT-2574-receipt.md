# Implementation receipt — PMAT-2574 — records for the pull requests merged after v1.39.0

verdict: PASS for the records; gate E stays red without the receipts of the external store.

## Identity

- ticket PMAT-2574 (forjar#2574); kind: docs.
- `.quorum/`: one record for each of #2528, #2529, #2537, #2541, #2544 and #2557.
- `docs/roadmaps/roadmap.yaml`: PMAT-2489 gets `release:v1.40.0`; rows for PMAT-2572, PMAT-2573 and PMAT-2574.
- `docs/audits/impl-PMAT-2540-receipt.md`: the receipt that gate A misses.

## How the review was made

- After the merge, on each merge commit against its first parent. The records say so.
- Three separate lanes (correctness, evidence, scope and records) tried to refute the claims of each pull request. They refuted none.
- A round that refutes nothing must show that it looked. Three new judges got the claims with two or three false ones mixed in and did not get told that this was done. They refuted all 13 false ones, each by three of three. Their answers are in the evidence files as they gave them.
- **One of the three found a fault that the lanes had missed** in #2544: a failed import does not always exit 1. The other two let the claim stand, so the vote counts it as not refuted. A run of the built program then showed that the one was right (PMAT-2575). The record of #2544 says so.
- In #2528 the vote refuted one real claim, and only for its wording: the NO-GO stands on line 3 of the receipt, not on the first line. That is a fault of the claim, not of the change.
- All of them are of the same model family as each other. What nobody judged stands in the reports of the lanes.

## Falsifier

- `dogfood_receipt_status` (`scripts/dogfood/lib/receipt.sh`), with merge commit and parent, says "ok" for each of the six records. Without the canary block it refuses five; the one of #2528 has a refuted claim and passes without it.
- `scripts/release-goal.sh sync --check` named PMAT-2489 before and names it no more.

IMPL-PMAT-2574-RECEIPT-END
