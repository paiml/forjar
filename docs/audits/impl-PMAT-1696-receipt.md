# Implementation receipt — PMAT-1696 — the release ledger has a row for every tag

verdict: PARTIAL — the rows are written and true; gate T stays red, for the reasons below.

## Identity

- ticket PMAT-1696 (forjar#1696); kind: docs. Written on 2026-12-27.

## What was measured

`scripts/release-goal.sh window <tag>`, unchanged, with the pull requests read from the REST API of GitHub and handed to it in place of `gh pr list`. That is a measurement, not a run of the release gate.

| Tag | PRs | PRs that name no ticket | Dogfood receipt | Crux document |
|---|---|---|---|---|
| v1.34.2 | 88 | 4 | none | yes |
| v1.34.3 | 41 | 38 | none | none |
| v1.35.0 | 340 | 337 | none | none |
| v1.35.1 | 105 | 103 | none | none |
| v1.36.0 | 212 | 212 | none | yes |
| v1.37.0 | 20 | 20 | none | yes |
| v1.38.0 | 8 | 0 | none | yes |

## What cannot be closed with a true record

- The 714 pull requests without a ticket. #1026, #1218, #1219 and #1255 have rows of their own, but the test of the alias map wants a `Pmat-Ticket` line in the squash commit, and three of the four have none. The map is unchanged.
- The seven dogfood receipts. The gates were not all run on those tags.
- The cookbook locks forjar 1.34.3, so no release after it was built with it.

IMPL-PMAT-1696-RECEIPT-END
