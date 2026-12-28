# Implementation receipt — PMAT-2570 — twelve flags end on a ring

verdict: PASS.

## Identity

- ticket PMAT-2570 (forjar#2570); kind: code. Written on 2026-12-28, before the merge.

## What changed

- Eleven flags of `graph` and one of `validate` follow dependencies with no end on a ring. They ask `refuse_ring` first now, which names the ring; the exit code is 1.
- `refuse_ring` does not judge a dependency that is not in the file: nine of the twelve read the file without its includes, so one from an included file is missing there. Their output on such a file is as before.

## Measured

`every_flag_ends_on_a_ring` and `every_flag_ends_on_a_ring_with_others` run every flag of `graph` and `validate` that takes no value, ten seconds for each: on a ring of three, and on one with a resource before it and one after it. On `c4696b6b` twelve do not end by themselves in the second and ten in the first; with the change all do. `the_ring_is_named` checks the text and the exit code, `a_dependency_from_an_include_is_no_ring` a config with an include. A flag that takes a value is not run.

## Review before the merge

Three lanes. The change before this one refused a dependency from an included file (one lane) and left out the two flags that end on a pure ring only (two lanes). Both are repaired and have a test.

IMPL-PMAT-2570-RECEIPT-END
