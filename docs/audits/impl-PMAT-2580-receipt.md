# Implementation receipt — PMAT-2580 — the policy timing test measures the evaluation, not the scheduler

verdict: PASS for the change as written; the reviews are on the pull request.

## Identity

- ticket PMAT-2580 (forjar#2580); kind: code, test only. Found when `examples-validate` of #2579 failed with 248 ms.
- `f3200_3_policy_eval_performance` measures up to 20 times and stops at the first run under 50 ms. Before, it measured once. The limit stays 50 ms.

## Falsifier

- With a pause of 60 ms put into the measured part, the test fails 5 of 5 times with 5 samples and 3 of 3 with 20 (`took 63ms`).
- Three series of 20 runs each on 4 cores with 12 busy loops, the test at the lowest priority:

| Test | Failed |
|---|---|
| one sample, as before | 30 of 60 |
| up to 20 samples | 1 of 60 |

- Best of 5, the number of #647, still failed 3 of 60 in the same way (one sample then: 9 of 60), so it is 20 here.

## Limits

- The numbers depend on the load. A machine that is starved for long can still turn the test red.
- An evaluation that is too slow only now and then is no longer found by this test.

IMPL-PMAT-2580-RECEIPT-END
