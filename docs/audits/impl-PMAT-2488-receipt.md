# Implementation receipt — PMAT-2488 — an unsafe notify command does not stop self-repair

verdict: PASS for the change described here; the review is on the pull request.

## Identity

- ticket PMAT-2488 (forjar#2488); kind: code. Written on 2026-12-27, before the merge.

## What changed

- `hook_safety::drop_unsafe_notify` takes a notify command that fails I8 out of the config. `apply_scope::resolve` calls it for an unattended run only, before the check that refuses, and prints one warning per command.

## Falsifier

- `tests/falsification_group_13/falsification_2488_repair_runs_past_an_unsafe_notify.rs`, with the real program, for `drift --auto-remediate` and `agent --auto-apply` and each of the three notify commands. Without the change under `src/`: `repaired nothing`. With it: 3 of 3 pass.
- The two tests that pass before and after hold what must not change: an unsafe `pre_apply` or `post_apply` refuses the repair, and `apply --yes` and `validate` refuse every unsafe command.
- Exit codes with an unsafe `on_drift`: 1 for `drift --auto-remediate`, 0 for `agent --auto-apply`, as with 1.37.0.

## Not covered

- `watch --apply` and `forjar trigger` count as started by hand and still refuse.

IMPL-PMAT-2488-RECEIPT-END
