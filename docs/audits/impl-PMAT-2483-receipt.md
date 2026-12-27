# Implementation receipt — PMAT-2483 — commands under policy: get the shell safety check

verdict: PASS for the change as merged; no independent review took place before the merge.

## Identity

- ticket PMAT-2483 (forjar#2483), opened after the merge of #2472 (`3a6121d4`); kind: code. Written on 2026-12-27, after the merge.

## Falsifier

- `src/cli/tests_policy_hook_refusal.rs`; two builds on the same config, 1.37.0 and main: 1.37.0 runs `curl ... | sh` in `policy.pre_apply` and exits 0, main exits 3 and writes nothing.
- Checks on the pull request: 14 passed, 11 skipped. Every workflow run on the merged commit: success.

## Not measured

- No comment or review was on the pull request when it was merged, and no quorum record exists for it.
- The later reviews of #2477 read the behaviour and found effects that #2472 does not name: `drift --auto-remediate` and `agent --auto-apply` stop repairing when the config holds such a command. The changelog of 1.38.0 says so.

IMPL-PMAT-2483-RECEIPT-END
