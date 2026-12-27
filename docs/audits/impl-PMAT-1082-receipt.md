# Implementation receipt — PMAT-1082 — speed and correctness of the gates

verdict: PASS for the parts listed here; the ticket itself stays open for its other parts.

## Identity

- ticket PMAT-1082 (forjar#1082), an umbrella ticket; kind: ci. Parts merged after v1.38.0: #2471, #2475, and the pull request that adds this file.

## Parts

- #2471: five helper scripts have no bashrs errors left (gate B, arm 4b had counted 17).
- #2475: the Coverage job checks out the whole history. Two tests of gate T's alias map ask git for named commits and failed on every release tag from v1.35.1 to v1.38.0 for want of it.
- This part: the Coverage job measures the whole workspace, as gate F does.

## Falsifier

- Run 52125828919 of Coverage on `739fd926`, after #2475: the two tests pass, and the job is still red, line coverage 94.05 % against a floor of 95 %. All 14686 lines of `crates/forjar-contracts` count as missed, because without `--workspace` the tests of that crate do not run. Gate F, which has `--workspace`, measured 96.91 % on the tree of v1.38.0.
- A test compares the scope of the job with that of gate F and is red without `--workspace`.

## Review

- #2471 and #2475: a REVIEW PASS for the merged head stands on each pull request.

## Not measured

- The first run on a release tag with all three parts comes with the next release.

IMPL-PMAT-1082-RECEIPT-END
