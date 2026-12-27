# Implementation receipt — PMAT-2478 — budget_remove_dirs keeps what it cannot prove is saved

verdict: PASS for the change as written; an independent review was not done when this was written.

## Identity

- ticket PMAT-2478 (forjar#2478); kind: code. Points 1 to 9, 14 and 15 of the review of #2477, and points 1 to 7 of the review of #2479.
- files: `src/resources/disk_budget/named.rs`, `named_tests.rs`, `named_review_tests.rs`, `mod.rs`, `src/cli/{apply,apply_scope,drift,observe}.rs`, `src/core/planner/hashing.rs`, `contracts/disk-budget-v1.yaml`

## Review

- REVIEW PASS on [#2479](https://github.com/paiml/forjar/pull/2479#issuecomment-8120072929), head `e75ef500`, written after this receipt and before the merge. No quorum record exists.

## Falsifier

- `cargo test --lib named::tests`, the tests of this change on the `named.rs` of `c86289cd`: 11 passed, 10 failed.
- The same tests with the fix: 21 passed, 0 failed.
- As root with real mounts, on throwaway clones: kept with a bind mount inside (the files at its source stayed), kept when mounted in another mount namespace, kept when only the parent folder is mounted there and a process is in the clone, kept when edited, removed when clean.
- Point 14, with the real binary: `drift --auto-remediate` removed the clone before the change and keeps it now. `agent --auto-apply` keeps it. `apply` still removes it.
- The review of #2479, four tests on the head it reviewed plus point 14 (`daf05edb`): 22 passed, 4 failed. With the fix: 26 passed, 0 failed (25 tests of the two files and one other that the filter `named::` matches). Point 5: `a_bare_clone_inside_is_kept` failed for a bare clone called `my backup` before its fix.
- As root in a process namespace where root sees every process: kept when a process uses the clone under the source path of a bind mount above it, removed when nothing does.

## Not measured

- What the header of `src/resources/disk_budget/mod.rs` lists as not seen: overlay layers, `--shared` clones, graft files.
- `watch --apply`: it uses the same switch, and no test runs it.
- docker itself: a mount namespace from `unshare` stands for it.
- A process or a mount that arrives between the last check and `rm`.
- `/proc` with processes hidden from root by another process namespace.

IMPL-PMAT-2478-RECEIPT-END
