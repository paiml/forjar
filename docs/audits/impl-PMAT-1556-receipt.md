# Implementation receipt — PMAT-1556 — forjar disk comply and image comply

verdict: COMPLETE

## Identity

- ticket PMAT-1556 (forjar#1556); kind: code. Written on 2026-12-27.

## First part: one report

- `src/cli/comply.rs`: the reading of the config and the report no longer depend on the rules of `validate`, so the next two commands can use them. `--rule connectivity` says why it is refused.

Measured: before and after, `forjar comply` exits the same and finds the same on all 117 configs in `examples/`, as text and as JSON. The findings were sorted for this, because the order in which `validate` prints them changes from run to run, and one rule was left out, `resource-dependency-depth-variance`, whose last digit does.

## Second part: `forjar disk comply`

- `src/cli/disk_comply.rs`: three rules, judged on the computer the command runs on. The `disk_budget` resources of the config give the floor and the cleanup rules.
- `on_this_computer` in `src/cli/comply.rs`: the resources of this computer with their templates resolved; what is `absent` asks for nothing.

Falsifier: `tests/falsification_group_09/disk_comply.rs` breaks each rule alone: a floor above the disk, no `TMPDIR`, a cleanup rule on another directory or of another kind. An unknown floor is no verdict, never a pass. From the review of #2509 and #2513: a `TMPDIR` with a slash at the end, with `..` in it or behind a link; a budget that is `absent`; no budget at all; a templated `path`.

Not covered: that the cleanup rule was applied and its timer runs. `forjar check` and `forjar drift` ask that.

## Third part: `forjar image comply`

- `src/cli/image_comply.rs`: runs the check script of each pinned resource, which asks the program with `--version`. It runs programs that the config names, so its intent is `act`.

Falsifier: `tests/falsification_group_09/image_comply.rs`: another version, a missing program, a record that names another version than the program, a pin that can not be asked. From the review of #2513: a tag or a version that comes from `params`, and one JSON document also when nothing is pinned.

Not covered: a pin of apt, uv, pip or npm has no verdict; `when:` is not read.

IMPL-PMAT-1556-RECEIPT-END
