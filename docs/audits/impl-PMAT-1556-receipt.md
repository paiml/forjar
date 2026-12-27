# Implementation receipt — PMAT-1556 — forjar disk comply and image comply

verdict: COMPLETE

## Identity

- ticket PMAT-1556 (forjar#1556); kind: code. Written on 2026-12-27.

## What changed

- `src/cli/disk_comply.rs`: three rules, judged on the computer the command runs on. The `disk_budget` resources of the config give the floor and the cleanup rules.
- `src/cli/image_comply.rs`: runs the check script of each pinned resource, which asks the program with `--version`.
- `src/cli/comply.rs`: the report is shared.

## Falsifier

<<<<<<< HEAD
- `tests/disk_comply.rs` breaks each rule alone: a floor above the disk, no `TMPDIR`, a cleanup rule on another directory or of another kind. An unknown floor is no verdict, never a pass.
- `tests/image_comply.rs`: another version, a missing program, a record that names another version than the program, a pin that can not be asked.
=======
- `tests/falsification_group_09/disk_comply.rs` breaks each rule alone: a floor above the disk, no `TMPDIR`, a cleanup rule on another directory or of another kind. An unknown floor is no verdict, never a pass.
>>>>>>> claude/PMAT-1556-disk-image-comply

## Not covered

- That the cleanup rule was applied and its timer runs. `forjar check` and `forjar drift` ask that.
- `image comply`: a pin of apt, uv, pip or npm has no verdict; `when:` is not read.

IMPL-PMAT-1556-RECEIPT-END
