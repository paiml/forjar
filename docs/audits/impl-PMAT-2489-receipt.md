# Implementation receipt — PMAT-2489 — the store-import tests run no real import

verdict: PASS for the change as written; the reviews are on the pull request.

## Identity

- ticket PMAT-2489 (forjar#2489); kind: code.
- `src/cli/store_import.rs`: the step that runs the provider is passed in; the command passes the same one as before. `src/cli/tests_store_import.rs`: the tests pass a stand-in.

## Falsifier

- All test programs of `f41cead1` ran in a box without network in which `sudo`, `systemctl`, `apt-get`, `dpkg`, `docker`, `crontab`, `mount` and others are replaced by programs that write the call down and fail. Before: `apt-get install` three times and `docker create` twice, all from these tests. The same tests also tried cargo, uv, tofu, apr, nix and terraform; the last two were not installed on that machine.
- After: these tests make no call at all.
- The tests now fail if the wrong provider, reference or version is handed on. Before, they passed whatever the import answered.

## Not measured

- `execute_import` over the local, SSH or a real container transport. Two new tests run it through a stand-in container runtime with a stand-in `cargo` (`tests/fixtures/fake-runtime`): what was installed is stored, and a failed provider leaves nothing behind. Before, no result of it was checked.
- The command answers OK for a failed import. That is unchanged, and one test says so; the decision is open on the ticket.

IMPL-PMAT-2489-RECEIPT-END
