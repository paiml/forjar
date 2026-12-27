# CRUX Audit — forjar 1.37.0

## Method

**When, and from what.** Written on 2026-12-26, last revised on 2026-12-27 against origin/main `7f9e2114`
and the `[1.37.0]` section of `CHANGELOG.md`. Gate H
(`scripts/dogfood/crux-reconcile.sh`) reads 6 behaviour paragraphs in that
section; each has one row below.

**Who wrote it.** Written by a Claude model; reviews are recorded on the pull request.

**What was measured, and what was not.**

- Rows marked `measured` compare two binaries on the same files: the published
  1.36.0 `x86_64-unknown-linux-musl` archive and a release build of main at
  `5f1d3328`. They were not measured again at `7f9e2114`; the two commits
  between change a contract, tests, an example and how the executor looks for one
  marker line, and touch none of the measured commands.
- The other forjar halves were read from the source at `70da6f0e`; `7f9e2114` changes none of them.
- Every comparator is `not_measured`: the text is from each project's public
  documentation as the author knows it; no comparator was installed or run, and
  no version is claimed. `not checked` marks a point the author does not know.

This file records that a comparison was written for each behaviour. It is not
evidence that forjar matches or beats any system named here.

## Reconciliation

| Behaviour | Systems | What the comparison found |
|---|---|---|
| The library can generate an apply script for one mode, create or update | Terraform, Pulumi, Crossplane | forjar: the caller names the mode, and a guarded type without a script for it is refused. Read from source. Evidence: `src/core/codegen/dispatch_guarded.rs` (`apply_script_mode`), `src/core/codegen/tests_dispatch_guarded.rs`. Comparators (`not_measured`): Terraform providers, Pulumi providers and Crossplane's external clients each have separate create and update functions. Difference that stays: those three use the split for real resources; forjar has no resource type that does yet. |
| forjar validate and forjar lint fail on a generated script that forjar apply would refuse (#2457) | Terraform, Ansible, Kubernetes | forjar: `measured`, a task that pipes curl into sh: 1.36.0 `validate` and `lint` exit 0 and `apply` fails; main exits 3 from both. Evidence: `src/core/purifier.rs` (`validate_config_scripts_i8`), `src/cli/tests_validate_core_c.rs`. Comparators (`not_measured`): `terraform validate` checks a configuration without reaching any provider API; ansible-lint, a separate tool, has rules for shell tasks; a Kubernetes server-side dry run passes through the admission checks that a real request meets. Difference that stays: `forjar verb call validate`, `lint --sarif` and `validate` with `--exhaustive`, `--deep` or `--policy-file` still pass the same file (`measured`); a bad `pre_apply` or `post_apply` hook on a resource passes `validate` and `lint` and is refused by `apply` (`measured`); and `validate` also refuses a resource that `when` would skip (`measured`). |
| In the forjar library, DriftArgs.file is now Option | Terraform, Pulumi, Kubernetes | forjar: a public field changed its type, a source-level change for a library user, in a minor release. Read from source. Evidence: `src/cli/commands/misc_args.rs`. Comparators (`not_measured`): Terraform keeps its core Go packages under `internal/`, so other programs cannot import them; Pulumi publishes SDKs as the supported way to drive it from code; Kubernetes publishes `client-go` as a separately versioned library. Difference that stays: forjar exposes its CLI types from the same crate as the binary. |
| forjar drift -f FILE fails when FILE does not exist (#2459) | Terraform, Ansible, Kubernetes | forjar: `measured`, a missing file with a clean saved state: 1.36.0 exits 0, main exits 1 and names the file; the same with `--dry-run`. Evidence: `src/cli/drift.rs` (`load_drift_config`), `src/cli/tests_drift.rs`. Comparators (`not_measured`): Terraform fails on a `-var-file` that does not exist; `ansible-playbook` fails on a playbook that does not exist; `kubectl diff -f` fails on a path that does not exist. The finding: a named input that is missing is an error in all three, and now in forjar. |
| A service that is not declared running is no longer started by restart_on (#2458) | systemd, Ansible, Puppet | forjar: `reload-or-restart` is generated for `state: running` only. Read from source. Evidence: `src/resources/service.rs`, `src/resources/tests_service.rs`. Comparators (`not_measured`): systemd documents that `reload-or-restart` starts a unit that is not running and has `try-reload-or-restart` for the other case; Ansible's `state: restarted` also starts a stopped service, so the author of a handler decides; Puppet's service type restarts on a refresh only when the service is running. Difference that stays: a service that forjar holds only as `enabled` or `disabled` gets no reload at all, even when it is running. |
| forjar plan --machine NAME --out FILE writes only that machine's resources (#2456) | Terraform, Ansible, Salt | forjar: `measured`, a config with two machines: the plan file of 1.36.0 lists all four resources in `execution_order`, that of main lists the two of the named machine. Evidence: `src/cli/plan_selector.rs` (`keeps_only_matching_machine_in_execution_order_and_unprobed`). Comparators (`not_measured`): a Terraform plan made with `-target` holds the named resources and what they depend on; Ansible's `--limit` and Salt's targeting restrict a run to the named hosts. Whether any of the three writes the restricted order to a file: not checked. |
