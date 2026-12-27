# CRUX Audit — forjar 1.38.0

## Method

**When, and from what.** Written on 2026-12-27 against the `[1.38.0]` section of
`CHANGELOG.md`. Gate H (`scripts/dogfood/crux-reconcile.sh`) reads 5 behaviour
paragraphs in that section; each has one row below.

**Who wrote it.** Written by a Claude model; reviews are recorded on the pull request.

**What was measured, and what was not.**

- Rows marked `measured` compare two debug builds on the same files: the tag
  `v1.37.0` (`608c6504`) and the branch of #2476 at `22176611`.
- Every comparator is `not_measured`: the text is from each project's public
  documentation as the author knows it; no comparator was installed or run, and
  no version is claimed. `not checked` marks a point the author does not know.

This file records that a comparison was written for each behaviour. It is not
evidence that forjar matches or beats any system named here.

## Reconciliation

| Behaviour | Systems | What the comparison found |
|---|---|---|
| forjar apply refuses an unsafe command under policy: (#2472) | Terraform, Ansible, Salt | forjar: `measured`, `curl ... \| sh` in `policy.pre_apply`: 1.37.0 runs it, writes the resource and exits 0; the new build exits 3 and writes nothing. Evidence: `src/core/hook_safety.rs`, `src/cli/tests_policy_hook_refusal.rs`. Comparators (`not_measured`): Terraform's `local-exec`, Ansible's `shell` module and Salt's `cmd.run` run the command they are given; none of the three inspects its text. Difference that stays: the check reads text, so it can be passed; `curl ... \| sudo -E bash -` and `bash <(curl ...)` are not refused. |
| forjar validate and forjar lint report unsafe hooks too (#2472) | Terraform, Ansible, Kubernetes | forjar: `measured`, an unsafe hook under `policy:` and one on a resource: 1.37.0 `validate` and `lint` exit 0 for both, the new build exits 3. Evidence: `src/core/purifier.rs` (`validate_config_scripts_i8`), `src/mcp/tests_validate_i8.rs`. Comparators (`not_measured`): `terraform validate` does not judge the text of a provisioner command; ansible-lint, a separate tool, has rules for shell tasks; a Kubernetes server-side dry run passes through the admission checks of a real request. Difference that stays: `validate` with `--exhaustive`, `--deep` or `--policy-file`, and commands under `data:`, are not covered. |
| forjar lint --sarif exits with code 3 when forjar apply would refuse the config (#2472) | Ansible, Terraform, Kubernetes | forjar: `measured`, a task that pipes curl into sh: 1.37.0 `lint --sarif` exits 0, the new build exits 3; both print the report. Evidence: `src/cli/lint.rs`. Comparators (`not_measured`): ansible-lint can write SARIF and its exit code does not depend on the format; `terraform validate -json` exits non-zero for an invalid configuration; `kubectl` has no SARIF output as far as the author knows. |
| The shell check uses bashrs 8.2.0; it was 7.4.2 (#2474) | Ansible, Nix, Terraform | forjar: `measured`, `[ "$HOME" = continue ]` in a task: 1.37.0 `validate` exits 3, the new build exits 0. On 224 example and cookbook configs, `validate` printed the same with both linter versions. Evidence: `src/cli/tests_validate_core_c.rs`. Comparators (`not_measured`): ansible-lint and TFLint, a separate tool for Terraform, are versioned apart from the engine, so a new rule does not change what an apply accepts; Nix's `writeShellApplication` runs ShellCheck at build time, from the pinned package set. Difference that stays: forjar's linter is part of the binary, so an upgrade of forjar can change what is refused. |
| disk_budget can remove named git clones (#2330) | Ansible, Puppet, systemd | forjar: `measured`, as root on a clone owned by another user: kept with an uncommitted file, kept while a process had its cwd inside, removed when clean, nothing to do on a second run. `measured`: 1.37.0 refuses the field as unknown. Evidence: `src/resources/disk_budget/named.rs`, `src/resources/disk_budget/named_tests.rs`. Comparators (`not_measured`): Ansible's `file` with `state: absent` and Puppet's `file` with `ensure => absent` and `force` delete a directory without looking at git or at processes; systemd-tmpfiles removes by path or age and skips entries that are locked. Difference that stays: forjar removes only a git clone, and does not fetch, so "pushed" is what the clone last saw. |
