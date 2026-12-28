# Implementation receipt — PMAT-2515 — a command that prints nothing

verdict: PASS.

## Identity

- ticket PMAT-2515 (forjar#2515); kind: code. Written on 2026-12-28, before the merge.

## What changed

- `hasher::hash_output` hashes what a command printed. Nothing hashes as no bytes.
- `output_equivalence: !command` and `ambient_inputs` use it. `plan --why` uses it for `content: ""`, and `status --config-hash` and the lock signatures (`lock-sign`, `lock-verify-sig`, `lock-verify-chain`, `lock-rotate-keys`) for an empty lock. A debug build no longer aborts there.
- Every hash of text that is not empty is the same as before. For empty text it is the BLAKE3 hash of no bytes, which `hash_string` computes where its debug assertion is off. That was read, not run with a release build.

## Measured

- Two tests fail with the old calls (`precondition violated — !input.is_empty()`) and pass now: `a_command_that_prints_nothing_is_an_input` and `a_normaliser_that_prints_nothing_has_a_hash`. A third pins the hash itself.
- `an_empty_content_is_compared_like_any_other` fails and passes the same way. That place was found by two review lanes. `config_hash_of_an_empty_lock` covers the third place, found by a run of every `status` flag, and the signatures, found by a review lane.

IMPL-PMAT-2515-RECEIPT-END
