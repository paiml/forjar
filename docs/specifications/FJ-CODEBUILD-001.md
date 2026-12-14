# FJ-CODEBUILD-001: CodeBuild projects, webhooks and iam_role as forjar resources

Status: spec, nothing built. Date: 2026-12-14. Builds on the `iam_role` declaration fields in `src/core/types/iam_role_types.rs`, which the parser refuses until its validator lands (W05a part 2).

Context: both PAIML websites build and deploy on AWS CodeBuild, and forjar manages all of it. GitHub Actions is not used for them. Today the PR gate project, its webhooks and its service role are set by hand-written shell: `deploy/codebuild-steps.sh` and `deploy/codebuild-check.sh` on branch `ci/codebuild-gate` of the site repository (HEAD 6c4b2b1e). This spec moves that into forjar with the `s3_bucket` pattern: `forjar apply` calls the `aws` CLI, and `check` asks AWS and compares every managed field.

## 1. Non-goals

- No Rust AWS SDK. FJ-SERVERLESS-001 section 0.1 decision 1 prefers the SDK for the neutral layer. These three types stay on the CLI pattern and move when the provider adapter lands.
- No delete. `state: absent` is refused for all three, as for `s3_bucket`. forjar never removes a role, project or webhook.
- No secret values. `cb_env` takes `PLAINTEXT` values only.

## 2. Resource shapes

Keys keep the existing prefixes. Every new field is optional and skipped when unset, so no existing resource's hash moves. Every type requires `aws_account` (12 digits). Apply and check both compare it with `sts get-caller-identity` before any other AWS call and refuse on a mismatch. The key name is fixed in PR 1.

### 2.1 iam_role

Fields are the existing `IamSpec`: `iam_role`, `iam_path`, `iam_description`, `iam_trust`, `iam_inline_policies`, `iam_managed_policy_arns`, `iam_max_session_duration`, `iam_tags`. No new fields.

- Validation: path is `/` or `/segment/`; trust entries are service principals; session is 3600..=43200; each inline policy is named and has statements with effect `Allow` or `Deny` and actions in `service:Action` form.
- Apply: `create-role` when absent (path, trust, description, tags); `put-role-policy` per declared inline policy; `attach-role-policy` per managed ARN.
- Refusal: apply refuses before any write when the live role has an attached policy not declared, an inline policy not declared, or a permission boundary. forjar does not detach or delete them.
- Check: `get-role`, `list-attached-role-policies`, `list-role-policies`, `get-role-policy` per inline policy. Compares path, description, trust document, session length, tags, each inline document and the attached set. A failed read is divergence, never a pass.

### 2.2 codebuild_project

- `cb_project`: project name.
- `cb_source_location`: HTTPS GitHub URL. Source type is fixed to `GITHUB` in v1.
- `cb_buildspec`: path to a file in the repository. Its bytes are the inline buildspec.
- `cb_status_context`: `buildStatusConfig.context`. Also `cb_report_status` (true) and `cb_clone_depth` (default 1).
- `cb_image`, `cb_compute`, `cb_privileged` (default false), `cb_image_pull` (fixed to `CODEBUILD` in v1).
- `cb_artifacts`: `NO_ARTIFACTS` only in v1.
- `cb_service_role`: role name, resolved to an ARN in `aws_account`.
- `cb_timeout_minutes`: 5..=480.
- `cb_concurrent_build_limit`: 1..=the account limit, not checked in v1.
- `cb_env`: map of name to `PLAINTEXT` value.

Apply: `create-project` when absent, else `update-project`.

Check: `batch-get-projects` compares every field above. The buildspec is compared byte for byte. `cb_env` is compared as a set.

Unrecorded live resource: when the project or role already exists and forjar state holds no record of it, apply reads it first. A full match is recorded. A mismatch is refused and nothing is written. This is the guard against an apply overwriting live state that nobody declared.

### 2.3 codebuild_webhook

- `cbw_project`: the project the webhook belongs to.
- `cbw_filter_groups`: list of groups; each group is a list of `{type, pattern, exclude}`. v1 accepts the filter types `EVENT`, `BASE_REF` and `HEAD_REF`, and refuses the rest.
- `cbw_comment_approval`: `ALL_PULL_REQUESTS` only in v1.
- `cbw_approver_roles`: list of roles, compared sorted.

Check: reads `batch-get-projects` `.webhook` and normalises it the same way as `codebuild-check.sh`. `EVENT` patterns are split on commas, trimmed and sorted. Approver roles are sorted. Unlike the shell check, `excludeMatchedPattern` is compared, default false. The shell normaliser drops that field, so a live filter that excludes its match passes it. Apply: `update-webhook`, or `create-webhook` when none exists.

## 3. Rules every PR follows

- Failing test first, against a fake `aws` in the style of `src/resources/s3_bucket/tests_fake.rs`. Canned JSON is replayed per call. Tests assert the exact write calls, and that a refusal makes zero write calls.
- Hashes: a golden test serialises one existing resource of each kind before and after the PR. The bytes must match.
- Type counts: `ResourceType::ALL` in `src/core/types/resource_type_all.rs` is `[Self; 37]`. `codebuild_project` and `codebuild_webhook` make 39, because `iam_role` is already a variant. The dispatch test `falsify_cd_001_002_every_resource_type_dispatches` in `src/core/codegen/tests_dispatch.rs` must see both new types dispatch.
- Coverage at least 95% (`cargo llvm-cov`). Clippy clean. No source file over 500 lines.
- Waits: IAM is eventually consistent. forjar uses a bounded retry on the read. The shell version uses `sleep 10`, which this spec does not carry over.
- No Python. Fixtures are JSON.

## 4. Implementation PRs, in order

Each adds 200 lines or fewer.

1. **iam_role validation.** Replace the refusal test `every_iam_role_is_refused_until_its_validator_lands` with an accept and refuse table. No AWS call. Acceptance: each bad path, trust entry, session length and policy is refused; the declared role is accepted; golden hash unchanged; `aws_account` is validated.
2. **iam_role check and apply.** Generator, dispatch arm and fake-backed tests. Acceptance: a live role with an extra attached policy, an extra inline policy or a permission boundary makes apply refuse with zero write calls. A matching live role passes check. A failed read fails check.
3. **CodeBuild types and refusal.** Add the `codebuild_project` and `codebuild_webhook` variants (`ALL` 37 to 39), their field structs and validation. Dispatch arms refuse apply until PRs 4 and 5 land. Acceptance: the list test and dispatch test pass for 39; golden hashes unchanged; a non-`PLAINTEXT` env type, an artifact type other than `NO_ARTIFACTS`, and a timeout of 0 are each refused.
4. **codebuild_project check and apply.** Create or update, field-by-field check, and the unrecorded-live rule. Acceptance: one fake-backed table row per managed field, each showing check failing on that field alone; a matching live project passes; apply over a mismatched unrecorded project makes zero writes.
5. **codebuild_webhook check and apply.** Filter normalisation, comment approval and roles. Acceptance: a live filter with `excludeMatchedPattern: true` fails check; `EVENT` lists that differ only in order or spacing pass; roles in another order pass.
6. **Gate example.** `examples/codebuild-gate/forjar.yaml` declares the gate role, project and webhook, plus the deploy webhook restriction, with `aws_account` taken from the environment. Acceptance: `forjar plan` against the fake shows no changes; a second `forjar apply` makes zero write calls; `make dogfood` stays green.

## 5. Open items

- The site's gate still runs from `deploy/codebuild-steps.sh`. Switching it to this resource set is a separate ticket in the site repository, after PR 6 lands. It changes a live gate and needs the operator's ruling.
- Not measured: CodeBuild and IAM API limits and pagination. Whether `batch-get-projects` returns a `webhook` object for a project that never had a webhook is to verify in PR 5.
- The spec reads `deploy/codebuild-steps.sh` from the branch HEAD. The file is tracked there but is missing from the working tree of the reference checkout, so the working tree was not used.
