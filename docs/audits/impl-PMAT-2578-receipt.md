# Implementation receipt — PMAT-2578 — the stand-in of the gate C reader test reads its input

verdict: PASS for the change as written; the reviews are on the pull request.

## Identity

- ticket PMAT-2578 (forjar#2578); kind: code, test only.
- `tests/falsification_group_11/falsification_dogfood_surface_mcp_reader.rs`: the stand-in server reads the two requests before it answers. The gate script does not change.

## Falsifier

The parity program of `scripts/dogfood/surface.sh`, 60 runs each, against the stand-in of the unterminated reply:

| Stand-in | Pause of 50 ms before the write | No pause |
|---|---|---|
| closes its input at once | not run | 3 of 60 empty |
| as before | 60 of 60 empty | 0 of 60 empty |
| reads two lines first | 0 of 60 empty | 0 of 60 empty |

The empty answer is the one the failed job showed; the program ends with `BrokenPipeError`.

## Limits

- Gate C itself still ends with a Python error when a server closes its input before the request. That is red, not green, and a real forjar does not do it.

IMPL-PMAT-2578-RECEIPT-END
