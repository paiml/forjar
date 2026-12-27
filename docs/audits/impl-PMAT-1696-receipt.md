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

## Labels and statuses

Compared by a script that reads both files: the tickets of each row, the `release:<tag>` labels and the statuses.

| Change | Tickets |
|---|---|
| label added, the row names the ticket | PMAT-1143, 1699, 1701 (v1.35.0); 535, 2144 (v1.35.1); 2484 (v1.38.0) |
| label added, merged since v1.38.0 | PMAT-920, 1082, 2482, 2489 (v1.39.0) |
| label `release:v1.34.3` taken away, no pull request of that window names the ticket | PMAT-526, 528, 529, 594, 607, 648, 664, 777 |
| set to completed: merged, issue closed, result looked up in the tree | PMAT-189 (#1296), 1699 (#1700), 1701 (#1705), 2144 (#2145) |
| `dogfood:` line taken out of the row of v1.34.2 | the file it named was never committed |

After it the labels of v1.34.3 to v1.38.0 and their rows agree both ways.

## What cannot be closed with a true record

- The 714 pull requests without a ticket. #1026, #1218, #1219 and #1255 have rows of their own, but the test of the alias map wants a `Pmat-Ticket` line in the squash commit, and three of the four have none. The map is unchanged.
- The seven dogfood receipts. The gates were not all run on those tags.
- Statuses. PMAT-2484 stays planned: bashrs 8 went in with #2474 and out with #2481. In v1.34.2 thirteen tickets have a merged part and are not finished: GH-731, 881, 1239, PMAT-876, 894, 913, 1082, 1150, 1160, 1166, 1167, 1168, 1169. The status arm of the gate wants "completed" for all fourteen, and that would be false.
- Two labels in v1.34.2, GH-1289 and GH-1290: no pull request of the window names them, and the row was booked before this ticket.
- The cookbook locks forjar 1.34.3, so no release after it was built with it.

IMPL-PMAT-1696-RECEIPT-END
