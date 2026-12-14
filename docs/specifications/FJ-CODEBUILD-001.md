# FJ-CODEBUILD-001: CodeBuild projects, webhooks and iam_role as forjar resources

Status: spec, nothing built. Revision 3, 2026-12-14. Builds on `src/core/types/iam_role_types.rs` (`IamSpec`, flattened into `Resource` through `cloud`). The parser keeps refusing `iam_role` until PR 4. Reference for what must be expressible: `deploy/codebuild-steps.sh` and `deploy/codebuild-check.sh` on the site repository (read only, not copied).

## 1. Scope and departures

- Manages the two PAIML websites on AWS CodeBuild. Pattern: `s3_bucket` (`forjar apply` calls the `aws` CLI; check reads live state and compares every managed field).
- Departures from FJ-SERVERLESS-001: (a) the aws CLI, not the Rust SDK (its decision 1), until the provider adapter lands; (b) `iam_role` applies its declared statements directly, not through the neutral `service_identity` grant plan of its section 1.1, and the limits in section 3 replace that plan's review; (c) the three types run on the control node only: `machine` must be `localhost` with `addr: 127.0.0.1`, refused at parse (its seam, option A); (d) the account-and-region target guard of section 2 is new; (e) a project forjar does not own can be declared observe-only (section 6).
- Non-goals: no delete (`state: absent` refused for all three); no secret values; no Python; no state-dependent logic inside generated scripts (section 4 says where it lives).

## 2. Target fields and guards

- All three types take `aws_account` (12-digit literal) and `aws_region` (required). They are a flattened `AwsTarget` struct, skipped when unset, and are added to the known-fields list (`src/core/parser/tests_known_fields_completeness.rs`). PR 1.
- `aws_account` is never template-resolved. The parser refuses any `{{` in it. It is listed as a deliberate exception in the resolver's completeness test (`src/core/resolver/tests_completeness.rs`, the list that test's failure message names), with that reason, so `every_string_field_on_resource_is_template_resolved` passes. `aws_region` is resolved like the other string fields.
- Every AWS call carries `--region aws_region`. Every apply and check first runs `aws sts get-caller-identity --region R` and refuses unless the account equals `aws_account`. `plan` makes no AWS call.
- State stays keyed by machine and resource id. The account and region pair is the identity check: `record_success` (`src/core/executor/resource_ops.rs`) stores both in the resource's details (PR 2). The desired-state hash covers both fields (they are not in `NON_IDENTITY_FIELDS`), so a changed pair plans Update, and the guard refuses an Update whose recorded pair differs from the declared one.

## 3. iam_role

- Fields: the existing `IamSpec` plus `aws_account` and `aws_region`.
- Validation (PR 1): path `/` or `/segment/`; trust entries are service principals; every trust statement carries `Condition.StringEquals["aws:SourceAccount"] = aws_account` (confused-deputy guard); session 3600..=43200; each inline policy is named, its statements are `Allow` or `Deny`, actions are `service:Action` with no `*`, and `Resource: "*"` is refused; `iam_managed_policy_arns` must be empty in v1, because check cannot read a managed policy document and so cannot bound what it grants.
- Trust normalisation: if the value is a string, percent-decode it, then parse JSON. Keep `Version`, and for each statement keep `Effect`, `Principal` (as `{Service: sorted list}`), `Action` and `Condition`. Drop `Sid`. Sort keys. Compare the result with the normalised declared document.
- Check (PR 3): `get-role`; `list-role-policies` and `list-attached-role-policies` and `list-role-tags`, each following its pagination marker to the end; `get-role-policy` per name. Compares path, description, trust, session length, the exact tag set, the set of inline policy names, each inline document, the attached set (must be empty), and that `PermissionsBoundary` is absent.
- Apply (PR 4 create, PR 5 update): `create-role` with path, trust, description, `--max-session-duration` and tags. On an existing role: `update-role` (description, session length), `update-assume-role-policy`, `tag-role` / `untag-role` to make the tag set exact, `put-role-policy` per declared inline policy. Attach and detach are not in v1.
- Refused before any write: an inline policy not declared, any attached policy, or a permissions boundary. forjar never detaches or deletes these.
- Waits: after `create-role`, a bounded read retry (6 reads, 2 s apart) replaces `sleep 10`.

## 4. Overwrite guard (PR 2; before every AWS-writing PR)

- Why not the script: `apply_script(&Resource)` cannot see state. The planner's `determine_present_action` (`src/core/planner/mod.rs`) returns `PlanAction::Create` exactly when the lock has no record for the resource. So the guard is a pre-apply step in `prepare_wave_resources` (`src/core/executor/machine_b.rs`, beside `classify_resource`). `execute_single_wave` (`src/core/executor/machine.rs`) calls `execute_wave_parallel`, so a width-1 wave and a wide wave share this path; PR 2 tests both widths.
- Planned Create (no record): the guard runs the type's `check` on the target and maps the exit code:
  - 0, full match: record Converged, run no apply script, no write;
  - 3, absent: run apply;
  - 1, managed fields differ: refuse with zero writes, unless `adopt_overwrite: true` is declared, then apply;
  - 2, unmanaged setting or policy present, boundary present, or failed or empty read: refuse; `adopt_overwrite` never overrides it.
- Planned Update (record exists): the guard first refuses a recorded account or region that differs from the declared pair. Then it runs `check`: 0 or 1 apply (managed fields are updated); 3 applies (recorded but absent, so it is created again); 2 refuses. `adopt_overwrite` does not apply to Update.
- `adopt_overwrite` (boolean, default false, all three types) is the operator's declared one-time overwrite of unrecorded managed fields. Remove it from the config after the first converged record; a plan that still carries it after that prints a warning.

## 5. codebuild_project

- Fields: `cb_project` (name); `cb_source_location` (HTTPS GitHub URL, source type fixed to `GITHUB`); `cb_buildspec` (path; its bytes are the inline buildspec, folded into the hash in PR 7); `cb_status_context`; `cb_report_status` (true); `cb_clone_depth` (1); `cb_environment_type` (fixed `LINUX_CONTAINER`); `cb_image`; `cb_compute`; `cb_privileged` (false); `cb_image_pull` (fixed `CODEBUILD`); `cb_artifacts` (fixed `NO_ARTIFACTS`); `cb_service_role` (role name; resolves to `arn:aws:iam::<aws_account>:role/service-role/<name>`, and the role must be a declared `iam_role` with path `/service-role/`); `cb_timeout_minutes` (5..=480); `cb_concurrent_build_limit` (1..=account limit, not checked in v1); `cb_env`: list of `{name, value, type}`; `cb_observe_only` (bool, default false; section 6).
- Validation (PR 6b): `type` must be `PLAINTEXT` (others refused). A PLAINTEXT name matching `(?i)secret|token|passw|credential|api.?key|private.?key`, or a value matching `AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{20,}|-----BEGIN`, is refused. `cb_status_context` `gate` is refused on a project whose role has deploy rights (section 6).
- Check (PR 8): `batch-get-projects`. The name must be in `projects`; `projectsNotFound` naming it means absent (exit 3). Any other exit, empty result or unparseable output is exit 2. Compares every field above; the buildspec byte for byte; `cb_env` as an ordered list including `type`; the service role ARN. Unmanaged settings must equal the default: `buildBatchConfig` (absent), `secondarySources` and `secondaryArtifacts` (empty), `projectVisibility` (PRIVATE), `logsConfig` (CloudWatch enabled, no group or stream override), `cache` (NO_CACHE), `vpcConfig` (absent), `fileSystemLocations` (empty), `encryptionKey` (absent), `source.insecureSsl` (false). Live fields not listed in this section are not compared in v1 (section 10).
- Apply (PR 9): `create-project` when absent, else `update-project`, sending every managed field. A `cb_observe_only` project gets no `create-project` or `update-project` call, ever.

## 6. codebuild_webhook, deploy rights and the observe-only project

- Fields: `cbw_project` (must be a declared `codebuild_project` in the same config); `cbw_filter_groups` (each group a non-empty list of `{type, pattern, exclude_matched_pattern}`, default false); `cbw_build_type` (fixed `BUILD`); `cbw_manual_creation` (false); `cbw_scope` (absent); `cbw_approval` (`ALL_PULL_REQUESTS` only; the API's `pullRequestBuildPolicy`); `cbw_approver_roles` (sorted). v1 filter types: `EVENT`, `BASE_REF`, `HEAD_REF`.
- Validation (PR 6b): an empty list of groups is refused; a group without an `EVENT` filter is refused; the number of groups is exact.
- Deploy rights, decided from the declared role, with no AWS call: a role has deploy rights unless it has no managed policy, no permissions boundary, and every `Allow` action in its inline policies is one of `logs:CreateLogGroup`, `logs:CreateLogStream`, `logs:PutLogEvents`. A project whose role is not a declared `iam_role` has deploy rights (fail closed). A `codebuild_webhook` whose filter groups contain an `EVENT` pattern naming `PULL_REQUEST_` is refused when its project has deploy rights. The gate role passes this rule; the deploy role does not.
- Observe-only project (`cb_observe_only: true`), for the deploy project, which forjar does not own: its check reads the project and compares only the fields the config declares, and always refuses `source.buildStatusConfig.context` equal to `gate`, as `deploy_ok` in `deploy/codebuild-steps.sh` does. Absent is exit 2 (refuse), never a create. Its apply sends no project call. Only its webhook is written.
- Check (PR 10): exact group count; per group, each filter's type, pattern (`EVENT` split on commas, trimmed, sorted), and `excludeMatchedPattern`; a live filter type outside the declared set is a divergence; `buildType`, `scopeConfiguration` and `manualCreation`; approval and approver roles (sorted set). `.webhook` absent on a present project is absent (to verify, section 10).
- Apply (PR 11): `create-webhook` with `--filter-groups` in the same call when absent; `update-webhook` with the same filters otherwise. The deploy webhook restriction uses `update-webhook` alone, as `apply:deploy-webhook` does in the reference script.
- Order, stop on first failure (`FailurePolicy::StopOnFirst`, the default in `src/core/types/policy.rs`): the deploy-webhook restriction (removes PR events) runs first; then `iam_role`; then `codebuild_project`; then `codebuild_webhook` additions. Declared with `depends_on`, in that order, in the example (PR 12). A PR event is never routed to deploy because the restriction lands before any gate resource is written.

## 7. Read, state, hash and output

- A failed or empty read is divergence (exit 2) for all three types. Absence is a result only where sections 4 and 5 say so.
- `state_query` prints the normalised managed fields as sorted-key JSON, or the single line `ABSENT`. `record_success` already stores its digest in `observed`.
- Output: each action's output is written to `state/<machine>/runs/<resource>.<action>.log` (`src/core/executor/run_capture.rs`), so write output persists. Every write call's stdout goes to `/dev/null`, as the reference script does, and check scripts print only normalised fields. The `create-webhook` response may carry a `secret`; whether it does is not measured, and the rule holds either way. PR 11 adds a fake whose create-webhook response includes `secret`, and asserts the run log does not contain it.
- Hash: the new fields are skipped when unset, so existing hashes do not move (the same pattern as the `cloud_*` and `s3_*` fields). `cb_buildspec` file bytes are folded into `hash_desired_state` in `src/core/planner/hashing.rs` as a component, after `canonical_source_content`, only when the field is set (PR 7). The GH-206 `source:` component is the precedent.

## 8. Tests in every PR

- Fake `aws` in the style of `src/resources/s3_bucket/tests_fake.rs`: stateful, not canned. `put-*` writes what the later `get-*` returns, every `--query` is compared with the expected expression (a typo answers BADQUERY, which no assertion accepts), and every call is logged. Tests assert the exact write calls; a refusal makes zero write calls.
- Golden hash: one existing resource of each kind serialises to the same bytes before and after the PR.
- Dispatch: `ResourceType::ALL` (`src/core/types/resource_type_all.rs`, `[Self; 37]` today; PR 6a makes 39). `falsify_cd_001_002_every_resource_type_dispatches` (`src/core/codegen/tests_dispatch.rs`, L357-406) checks a hand list of 22 types, and its only exception is `Recipe`. `prove_codegen_completeness` (`src/cli/prove.rs`, L146) skips only `Recipe`. PR 6a changes the test to iterate ALL, and adds the not-yet-enabled CodeBuild and iam_role types to the exception in both places. PRs 4, 9 and 11 remove their types from it. Whether the 15 types the hand list omits return Ok on a default Resource is not measured; if one does not, PR 6a names it as an exception and says why.
- Between PRs, a type that is not yet enabled is refused at parse, and its dispatch returns the same refusal. No config is accepted that dispatch cannot apply. `every_iam_role_is_refused_until_its_validator_lands` (`src/core/parser/tests_iam_role_declared.rs`) stays until PR 4 removes it.
- Acceptance: plan makes zero AWS calls; a second apply is NoOp, which `classify_resource` maps to Unchanged with no script run; a first apply over matching resources writes nothing and records; each managed field has one fake-backed row showing check fails on that field alone.
- Size: each PR adds at most 200 non-test lines. `s3_bucket` is 368 (`mod.rs` 131, `script.rs` 237), so no single PR here covers a whole type. Coverage at least 95%, clippy clean, no file over 500 lines, no Python.

## 9. PRs, in order

| PR | Scope | Writes AWS | Ticket |
|---|---|---|---|
| 1 | `AwsTarget` fields; account literal and resolver exception; iam_role validator (accept and refuse table); parser refusal kept | no | #2122 |
| 2 | Overwrite guard in `prepare_wave_resources`; exit-code protocol for Create and Update; `adopt_overwrite`; pair in details; width-1 and wide-wave tests; fake checks | no | #2129 |
| 3 | iam_role `state_query` and `check` (normaliser, paginated reads) | no | #2130 |
| 4 | iam_role apply, create path; parser accepts `iam_role` | yes | #2131 |
| 5 | iam_role apply, update path (description, session, trust, tags, policies); unmanaged refusals | yes | #2132 |
| 6a | codebuild types and fields, including `cb_observe_only`; parser refusal; `ALL` 39; dispatch test iterates `ALL`; codegen proof exception | no | #2133 |
| 6b | codebuild validation: `cb_env` rules, deploy rights, gate rule, filter groups, observe-only rules | no | #2139 |
| 7 | `cb_buildspec` content in `hash_desired_state` | no | #2134 |
| 8 | codebuild_project `state_query` and `check`, field by field | no | #2135 |
| 9 | codebuild_project apply (refused for observe-only); parser accepts `codebuild_project` | yes | #2136 |
| 10 | codebuild_webhook `state_query` and `check`; observe-only check | no | #2137 |
| 11 | codebuild_webhook apply; parser accepts `codebuild_webhook`; restriction-order test; secret-in-log test | yes | #2138 |
| 12 | `examples/codebuild-gate`: gate role, project, deploy observe-only project and webhooks, restriction first; fake-backed plan (no changes) and second apply (zero writes); `make dogfood` | fake | #2127 |

PR 2 merges before PR 4, the first AWS write. Each PR's tests are written first and fail first.

## 10. Open items

- Operator rulings before PR 4: the gate role's live trust lacks `aws:SourceAccount`, so its first apply is a managed change that needs `adopt_overwrite`. Before PR 11: the deploy webhook restriction changes a live webhook forjar did not record, so it needs `adopt_overwrite` too. The deploy project is observe-only (section 6): forjar never writes it.
- Not measured: CodeBuild and IAM API limits and pagination shapes; whether `batch-get-projects` returns `webhook` for a project without one (PR 10 fixture); the default values in section 5 (PR 8 reads them from a live fixture); whether `create-webhook` responses carry `secret`; the dispatch of the 15 types the hand list omits (PR 6a); live fields not listed in sections 5 and 6 are not compared in v1.
- Existing children #2123 to #2126 describe the superseded numbering. They stay open for the operator to close.
- The site's gate still runs from `deploy/codebuild-steps.sh`. Switching it to this resource set is a site-repository ticket after PR 12, and needs the operator's ruling.
