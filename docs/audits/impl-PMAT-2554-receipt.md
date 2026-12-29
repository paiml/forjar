# Implementation receipt — PMAT-2554 — a dry run never applies

verdict: PASS.

## Identity

- ticket PMAT-2554 (forjar#2554); kind: code. Written on 2026-12-28, before the merge.

## What changed

- `apply --canary-machine` beside `--dry-run` (or any of its older spellings that reach it), `--check`, `--diff-only` or `--output-scripts` is refused with exit 1. Before, it applied.
- `apply --refresh-only` beside `--dry-run` is refused with exit 1. Before, it wrote the state.
- `--encrypt-state`, `--backup` and `--snapshot-before` beside `--dry-run` write nothing, and `--force-unlock <ID>` removes no lock.
- `--dry-run-graph`, `--dry-run-verbose` and `--dry-run-cost` beside `--canary-machine` print as before: they never reached the canary.

## Measured

- Each of the 182 flags of `apply` ran beside `--dry-run`, `--check` and `--diff-only`. On 1.39.0 `--canary-machine` applied beside all three; now none applies. That run looked at `state/` too late to see the snapshots of `--backup` and `--snapshot-before`; a review lane found them, and another the lock.
- Not changed: `--pre-script`, `--pre-flight`, `--post-script` and `--post-flight` run their script beside `--dry-run`, and `--refresh-only` beside `--check`, `--diff-only` or `--output-scripts` gives way to them, as before.
- `a_mode_that_writes_is_refused_beside_a_look` and `a_dry_run_encrypts_nothing_and_saves_nothing` fail without the change. `a_canary_still_applies` is the control.

IMPL-PMAT-2554-RECEIPT-END
