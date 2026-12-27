# Implementation receipt — PMAT-1556 — forjar disk comply and image comply

verdict: PARTIAL, `disk comply` comes with #2509 and `image comply` with #2513

## Identity

- ticket PMAT-1556 (forjar#1556); kind: code. Written on 2026-12-27.

## First part: one report

- `src/cli/comply.rs`: the reading of the config and the report no longer depend on the rules of `validate`, so the next two commands can use them. `--rule connectivity` says why it is refused.

Measured: before and after, `forjar comply` exits the same and finds the same on all 117 configs in `examples/`, as text and as JSON. The findings were sorted for this, because the order in which `validate` prints them changes from run to run, and one rule was left out, `resource-dependency-depth-variance`, whose last digit does.

IMPL-PMAT-1556-RECEIPT-END
