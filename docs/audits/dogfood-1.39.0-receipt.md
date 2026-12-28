# forjar 1.39.0 dogfood receipt

verdict: NO-GO on the nine-gate bar at 3ae98eb8: gates B, E and T print FAIL, A, C, D, F, G and H print PASS; released with the three accepted by the maintainer.

Release commit `3ae98eb840975f28722c156b037f23a2cbcb9cc1`. Cookbook for gate D: paiml/forjar-cookbook `4be6afa9391e64e91851d419b0540daf479a1977`.
Date: 2026-12-28.

`make dogfood-release` does not exit 0 for this release. The red gates B, E and T were accepted by the maintainer for this release only.

| Gate | Result | Note |
|---|---|---|
| A harness | PASS | 28 of 28 PRs since v1.38.0 |
| B comply | FAIL | arms 1, 5 and 7, see below |
| C surface | PASS | 227 CLI names, 12 MCP tools, 12 HTTP verbs |
| D docs | PASS | 17 documented invocations, 98 cookbook configs |
| E quorum | FAIL | not measured: no quorum store was given |
| F coverage | PASS | line coverage 97.19% (floor 95%), from CI on this commit; vendored contracts suite 1363 passed, 44 ignored as recorded |
| G contracts | PASS | 46 contracts, 0 lint errors |
| H crux | PASS | 14 of 14 behaviour bullets reconciled |
| T tagged | FAIL | stops at four PRs of v1.34.2 that name no ticket |

A and H ran in a clone without the tag v1.39.0, so that they cover everything since v1.38.0.
The clean-room build of the release commit passed: 16537 tests, 0 failed. `cargo publish --dry-run` passed.

### Gate B, the red arms

| Arm | Measured | 1.38.0 | Limit |
|---|---|---|---|
| 1 comply | CB-2145: `CLAUDE.md` without `AGENTS.md` | same | none allowed |
| 5 CB-200 | 805 functions below grade A | 797 | 651 |
| 7 CB-2110 spec front-matter | 54 | 54 | 49 |
| 7 CB-2111 spec reviews | 54 | 54 | 49 |
| 7 CB-2112 ticket linkage | 63 | 65 | 35 |
| 7 CB-2114 release binding | 73 | 79 | 34 |
| 7 CB-2115 roadmap coherence | 106 | 104 | 43 |

No longer red since 1.38.0: arm 4b (bashrs errors in helper scripts, 17 then, 0 now) and arm 6 (the required check `gate` now depends on a dogfood job; judged by reading the workflow).

## After the release, on the published crate

`cargo install forjar --version 1.39.0 --locked` from crates.io in an empty `rust:1-bookworm` container (cargo 1.100.1), then the gate C and D scripts of tag `v1.39.0` against that binary. Both exit 0.

- Gate C: 227 CLI names, 12 MCP tools, 12 HTTP verbs; every declared name is live and every live name is declared.
- Gate D: 17 documented commands from the README run or parse; 98 of 98 cookbook configs validate.

### The cookbook, built after the release

The cookbook that gate D read before the release, `4be6afa9`, locks forjar 1.34.3, so it was never built against 1.39.0. paiml/forjar-cookbook#89 moved it to forjar 1.39.0 from crates.io after the release: commit `d3ddeb0647e31bdb33b31065fdcab7c908d49da4`, which the row in `docs/roadmaps/releases.yaml` names now. Its CI built it and planned 98 of 98 recipes.

Gate D once more, script of tag `v1.39.0`, the same published binary (sha256 `55525aa2649b5ef126a687e0ba8e1988d489b1a746345d953f33d190c4344569`), that cookbook, 2026-12-28T12:20:26Z: exit 0, 17 documented commands run or parse, 98 of 98 cookbook configs validate.

DOGFOOD-1.39.0-RECEIPT-END
