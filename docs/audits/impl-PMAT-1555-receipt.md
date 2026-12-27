# Implementation receipt — PMAT-1555 — forjar comply: every validate check flag as a rule, judged in one pass

verdict: PARTIAL, the command itself comes with #2507

## Identity

- ticket PMAT-1555 (forjar#1555); kind: code. Written on 2026-12-27.

## First part: the verdict and the judge

- `src/core/verdict.rs`: exit 0 pass, 1 fail, 2 no verdict, 3 contract broken (the exit codes that #1558 asks for).
- `src/core/comply_judge.rs`: what one `validate --check-*` flag found is read from its JSON, not from its exit code. On a bad config on which 39 rules find something, 8 flags exit 1; with `--json` 3 do.

Falsifier: `what_can_not_be_read_is_never_a_pass` (two lists, no list, no JSON, a killed rule), `findings_decide_and_the_exit_code_does_not`, and two tests in `verdict.rs`.

IMPL-PMAT-1555-RECEIPT-END
