# Implementation receipt — PMAT-1555 — forjar comply: every validate check flag as a rule, judged in one pass

verdict: COMPLETE

## Identity

- ticket PMAT-1555 (forjar#1555); kind: code. Written on 2026-12-27.

## What changed

- `src/cli/comply.rs`: the rules are read from the live arguments of `validate`; each runs in its own process.
- `src/core/comply_judge.rs`: findings are read from the JSON, not from the exit code.
- `src/core/verdict.rs`: exit 0 pass, 1 fail, 2 no verdict, 3 contract broken (the exit codes that #1558 asks for).

## Measured

- On a bad config on which 39 rules find something, 8 flags exit 1; with `--json` 3 do.
- 49 example configs: every one of the 125 rules gave a verdict on each. None of the 49 passes all rules; provenance, tag and pinning rules fail on 48. `--rule` picks a set that a repository can hold.

## Falsifier

- `tests/falsification_group_09/comply.rs` holds that every `--check-*` flag in the help of `validate` is judged or listed as not judged, that every judged one can be read, and the exit code for twelve calls.
- `a_file_name_is_a_name_whatever_it_looks_like`: a name that starts with a hyphen, and one that is no UTF-8. Both came from the review of #2507: the first gave no verdict, the second a panic.
- `what_can_not_be_read_is_never_a_pass`: two lists, no list, no JSON, a killed rule.

## Not covered

- Eleven flags print scores and `--check-connectivity` contacts the machines. They are listed, not judged.
- `src/cli/gate.rs` and the older commands keep their documented exit codes.

IMPL-PMAT-1555-RECEIPT-END
