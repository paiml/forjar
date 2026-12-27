# Implementation receipt — PMAT-1558 — apply --output is events or refused; formats are in --format

verdict: COMPLETE, the exit codes came with PMAT-1555 (#2520, #2507)

## Identity

- ticket PMAT-1558 (forjar#1558); kind: code. Written on 2026-12-27.

## What changed

- `src/cli/apply_format.rs`: `--format events`; `--output` with any other word than `events` is refused before anything runs.

## Measured

- v1.38.0: `apply --yes --output plan.json` exits 0, writes no such file, and applies.
- `apply` was the only command whose `--output` named no path. It still takes `events`.

## Falsifier

- `output_is_events_or_refused_and_never_ignored` in `tests/falsification_group_08/apply_format.rs`.

## Where the exit codes are

- `forjar comply` (PMAT-1555) has the four codes, in `core::verdict`. Commands that existed before keep their documented codes: 3 is a validation error there and 2 a partial result.

IMPL-PMAT-1558-RECEIPT-END
