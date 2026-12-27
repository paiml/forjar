# CRUX Audit — forjar 1.38.0

## Method

**When, and from what.** Written on 2026-12-27 against the `[1.38.0]` section of
`CHANGELOG.md`. Gate H (`scripts/dogfood/crux-reconcile.sh`) reads 5 behaviour
paragraphs in that section; each has one row below.

**Who wrote it.** Written by a Claude model; reviews are recorded on the pull request.

**What was measured, and what was not.**

- Rows marked `measured` compare two debug builds on the same files: the tag
  `v1.37.0` (`608c6504`) and main with #2481 and #2479.
- Every comparator is `not_measured`: the text is from each project's public
  documentation as the author knows it; no comparator was installed or run, and
  no version is claimed. `not checked` marks a point the author does not know.

This file records that a comparison was written for each behaviour. It is not
evidence that forjar matches or beats any system named here.

## Reconciliation

| Behaviour | Systems | What the comparison found |
|---|---|---|
| forjar apply refuses an unsafe command under policy: (#2472) | Terraform, Ansible, Salt | forjar: `measured`, `curl ... \| sh` in `policy.pre_apply`: 1.37.0 runs it, writes the resource and exits 0; the new build exits 3 and writes nothing. Evidence: `src/core/hook_safety.rs`, `src/cli/tests_policy_hook_refusal.rs`. Comparators (`not_measured`): Terraform's `local-exec`, Ansible's `shell` module and Salt's `cmd.run` run the command they are given; none of the three inspects its text. Difference that stays: the check reads text, so it can be passed; `curl ... \| sudo -E bash -` and `bash <(curl ...)` are not refused. |
| forjar validate and forjar lint report unsafe hooks too (#2472) | Terraform, Ansible, Kubernetes | forjar: `measured`, an unsafe hook under `policy:` and one on a resource: 1.37.0 `validate` and `lint` exit 0 for both, the new build exits 3. Evidence: `src/core/purifier.rs` (`validate_config_scripts_i8`), `src/mcp/tests_validate_i8.rs`. Comparators (`not_measured`): `terraform validate` does not judge the text of a provisioner command; ansible-lint, a separate tool, has rules for shell tasks; a Kubernetes server-side dry run passes through the admission checks of a real request. Difference that stays: `validate` with `--exhaustive`, `--deep`, `--strict-deps`, `--dry-expand` or `--policy-file`, and commands under `data:`, are not covered. |
| forjar lint --sarif exits with code 3 when forjar apply would refuse the config (#2472) | Ansible, Terraform, Kubernetes | forjar: `measured`, a task that pipes curl into sh: 1.37.0 `lint --sarif` exits 0, the new build exits 3; both print the report. Evidence: `src/cli/lint.rs`. Comparators (`not_measured`): ansible-lint can write SARIF and its exit code does not depend on the format; `terraform validate -json` exits non-zero for an invalid configuration; `kubectl` has no SARIF output as far as the author knows. |
| forjar drift does not run an unsafe on_drift command (#2472) | Ansible, Puppet, Terraform | forjar: `measured`, an `on_drift` command that pipes curl into sh, on a file that drifted: 1.37.0 runs it and exits 1, the new build warns, does not run it and exits 1. `measured`, the same config with `drift --auto-remediate`: 1.37.0 repairs the file, runs the command and exits 1; the new build repairs nothing, prints no warning and exits 3. `agent --auto-apply`: 1.37.0 repairs and exits 0, the new build repairs nothing and exits 3. Evidence: `src/cli/apply_helpers.rs` (`run_notify`), `src/core/hook_safety.rs`. Comparators (`not_measured`): Ansible's callback plugins and Puppet's report processors are code that the operator installs, and neither tool inspects it; `terraform plan -detailed-exitcode` reports a change by its exit code and leaves the alert to the caller. Difference that stays: a lost alert shows only as a warning, and a machine that repairs itself stops doing so until the command is changed. |
| disk_budget can remove named git clones (#2330) | Ansible, Puppet, systemd | forjar: `measured`, as root on a clone owned by another user: kept with an uncommitted file, kept while a process had its cwd inside, kept with a bind mount inside it, kept while another mount namespace had it mounted, removed when clean. `measured`: `drift --auto-remediate` and `agent --auto-apply` keep a clone that `apply` removes. `measured`: 1.37.0 refuses the field as unknown. Evidence: `src/resources/disk_budget/named.rs`, `src/resources/disk_budget/named_tests.rs`, `src/resources/disk_budget/named_review_tests.rs`. Comparators (`not_measured`): Ansible's `file` with `state: absent` and Puppet's `file` with `ensure => absent` and `force` delete a directory without looking at git or at processes; systemd-tmpfiles removes by path or age and skips entries that are locked. Difference that stays: forjar removes only a git clone, and does not fetch, so "pushed" is what the clone last saw. |
