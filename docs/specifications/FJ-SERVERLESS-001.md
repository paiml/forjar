# FJ-SERVERLESS-001 (rev 3): provider-neutral functions, queues, workflows, merge queue and compute pools in forjar; AWS first, Kubernetes second, Google Cloud third

Status: design plan, revision 3, 3 Dec 2026. Adds the cargo-lambda section, the merge queue, and the operator's four binding answers. Nothing was built or run. I had no checkout: I read paiml/forjar `main` and paiml/provable-contracts over raw.githubusercontent.com, so paths are repo-relative. Anything I did not read is "not measured". Statements about cargo-lambda, Kubernetes, NATS JetStream, Google Cloud and GitHub API behaviour come from general knowledge, not from anything read in this session, and are marked "to verify" where the design leans on them. aprender PR 7646 (MQ4 batch merge train with bisect on red) is cited from the brief; I did not read it.

## 0. Decisions and repo facts

### 0.1 Binding decisions (the operator, 3 Dec 2026)

| # | Decision |
|---|---|
| 1 | Rust AWS SDK inside forjar; no aws CLI, no CloudFormation |
| 2 | Plan as RDF, SHACL rejects before apply; pv contracts prove behaviour |
| 3 | Same function binary runs locally against our own queue and workflow runner; OpenTelemetry locally, X-Ray in AWS, one trace id |
| 4 | Workflows: webhook pipeline first, then merge queue, then spot lifecycle |
| 5 | Provider-neutral layer; aws now, kubernetes second (lab hardware first), gcp third |
| 6 | One enforcement chain of seven stages, runnable locally |
| 7 | Seam is option A: forjar re-invokes itself, control node only |
| 8 | Receiver, consumer and merge queue code live in forjar `examples/` |
| 9 | Large payloads: trimmed envelope plus refetch |
| 10 | Collector: OpenTelemetry Collector on the lab host, forwarding to X-Ray |
| 11 | cargo-zigbuild with pinned Zig for cross-compiles; `cargo lambda deploy` rejected |

### 0.2 What the repo says today

| Topic | Read in repo | Consequence |
|---|---|---|
| Handler model | `src/core/codegen/dispatch.rs` maps every `ResourceType` to three shell-script generators. No native Rust handler path. | Option A seam (1.3). |
| Expansion precedent | `Recipe` is expanded into concrete resources before codegen. | Neutral resources expand the same way. |
| `provider` field | `Resource.provider` exists; `cloud_instance` requires `provider: aws`. | Selects the provider. |
| AWS today | `s3_bucket`, `cloud_instance` generate `sh` calling the `aws` CLI. `ec2_spot_seat` has traits `Ec2Api`, `EvidenceSink`, `RunnerApi` and an adapter `AwsCli<R: CliRunner>`. | Trait-plus-fake pattern is copied; CLI adapter is replaced. |
| Dependencies | No `aws-sdk-*`. `tokio` optional under `cli`. `ureq` 3.4, `zip`, `sha2`, `hmac`, `base64`, `toml`, `rusqlite` (optional) present. `deny.toml`: crates.io only, plus git from the paiml org; MIT allowed. | SDK behind a feature. MSRV (rust 1.89), build time, binary size: not measured. |
| Build | No `cargo` resource type. `package` has a `cargo` provider. `build` (FJ-33) runs an opaque `command` and pulls one artifact. `forjar build` (FJ-2104) is `image` only; `--push` refuses authenticated registries. | Function builds use `build` plus packaging; registry auth PR needed. |
| CLI | `init`, `template`, `canary`, `promote`, `rollback`, `watch`, `contracts`, `prove` exist. No `new`. | `forjar new function` is a new subcommand. |
| RDF / SHACL | None. | New emitter and validator. |
| Policy engine | `PolicyRule` (FJ-220 / FJ-3200), single-field; `PolicyViolation`, severity `Error` blocks apply. | SHACL results reported as `PolicyViolation`. |
| Kill switch | `cloud_instance` refuses apply while a declared kill-switch path exists. | Runtime andon uses the same mechanism. |
| Tracing | `tracer.rs` (FJ-050): `TraceSpan` JSONL, FNV-derived ids, no `traceparent`. `otlp_export.rs` (FJ-563) spawns `curl`. | Extended (5.4). |
| Plan types | `ExecutionPlan`, `PlannedChange { resource_id, machine, resource_type, action, description }`. | RDF mapping basis. |
| pv | Subcommands include `validate`, `probar`, `kani`, `tla`, `verify-bindings`. Contract keys: `metadata`, `equations`, `proof_obligations`, `enforcement`, `falsification_tests`, `kani_harnesses`, `verification_summary`, `qa_gate`. | `metadata.references` required; other details not measured. |
| Gates | Files under 500 lines, coverage at least 95%, clippy clean, `make dogfood-release`; `mutants.toml` exists. | Every PR has fake-backed tests. |
| Possible defect | `ResourceType::AmiBake` appears to have no dispatch arm. | Confirm before the spot PRs. |

Not measured: executor per-resource code, `tripwire/drift.rs`, `config.rs`, `rollback` / `promote` semantics, the `contracts/` directory, the 7,600-line keeper, lab Kubernetes state, current CI duration and failure rate per repo.

## 1. Architecture

### 1.1 Three layers

| Layer | What it is | Who writes it |
|---|---|---|
| Neutral | Eight intent types: `function`, `queue`, `workflow`, `merge_queue`, `compute_pool`, `image_registry`, `service_identity`, `log_sink` | The operator |
| Rendering | Provider resources produced by expansion. aws: `lambda_function`, `lambda_url`, `sqs_queue`, `state_machine`, `iam_role`, `log_group`, `ec2_launch_template`, `ec2_fleet`, `ecr_repository`, `event_rule`. kubernetes: manifests. gcp: Cloud Run, Pub/Sub, Workflows, instance template, MIG, Artifact Registry, service account. | forjar; shown by `forjar plan --rendered` |
| Adapter | Typed API calls and reads behind traits, with fakes | forjar crates |

The YAML names intent; a provider maps it. Provider-specific keys exist only as namespaced overrides (`aws_*`, `k8s_*`, `gcp_*`), each listed in plan output.

### 1.2 Providers

| Provider | Order | Role |
|---|---|---|
| `aws` | Ships first | Lambda, SQS, Step Functions, EC2 fleet, ECR, IAM, CloudWatch Logs |
| `local` | Ships with aws | Our process runtime, queue and workflow runner. Second implementation from day one. |
| `kubernetes` | Second | Lab hardware (gx10, intel, lambda), then EKS or GKE |
| `gcp` | Third | GCE Spot, Cloud Run, Pub/Sub, Workflows, Artifact Registry |

Naming hazard: the lab host "lambda" versus AWS Lambda. This plan says "lab host lambda" and "Lambda function".

### 1.3 Seam (decided: option A)
- `forjar provider check|apply|state-query --resource <id> -f <file>`.
- Dispatch rows for rendered types emit a one-line script calling it. Codegen, transport, hash, state and events are untouched.
- `state-query` prints canonical JSON from API reads; existing BLAKE3 hashing gives drift.
- Control node only: `machine: localhost` is required and validated.
- Still to read before W03: how the executor hashes and stores script output.

### 1.4 Crates
- `crates/forjar-neutral`: neutral types, `Provider` trait (`render`, `observe`, `capabilities`), workflow model, expansion.
- `crates/forjar-aws`: service traits, fakes, SDK adapters behind `aws-sdk`.
- `crates/forjar-local`: runtime, queue, workflow runner.
- Later `crates/forjar-k8s`, `crates/forjar-gcp`.
- `examples/webhook-pipeline/`, `examples/merge-queue/`: receiver, consumer and merge queue code (decision 8).
- Rules from `ec2_spot_seat/api.rs`: failed read is `Err`; every create is idempotent by token or name.
- Capabilities: a neutral resource asking for something the provider lacks fails at render time by capability name.

### 1.5 Target guard
Each stack declares its target (aws account and region, kube context and cluster UID, or gcp project). Apply reads the live identity first and refuses on mismatch.

## 2. (a) YAML shapes

Keys follow the flattened-prefix convention. Top-level `resources:` layout is from the README; `config.rs` not measured.

### 2.1 Neutral YAML

```yaml
resources:
  receiver-build:
    type: build
    machine: localhost
    working_dir: examples/webhook-pipeline
    command: cargo zigbuild --release --locked --target x86_64-unknown-linux-musl --bin receiver
    source: target/x86_64-unknown-linux-musl/release/receiver
    target: /var/forjar/artifacts/receiver-x86_64

  receiver:
    type: function
    provider: aws                            # aws | local | kubernetes | gcp
    machine: localhost
    fn_name: gh-webhook-receiver
    fn_crate: examples/webhook-pipeline      # used for the Cargo metadata agreement check
    fn_binary: /var/forjar/artifacts/receiver-x86_64
    fn_arch: x86_64                          # x86_64 | arm64
    fn_memory_mb: 256
    fn_timeout_s: 5
    fn_identity: receiver-id
    fn_log_sink: receiver-logs
    fn_tracing: true
    fn_collector: sidecar                    # aws: collector as a Lambda extension
    fn_release_channel: live
    fn_keep_revisions: 5
    fn_max_concurrency: 10
    fn_env:
      ROUTER_REF: "{{ref.router.channel}}"
      GH_SECRET_REF: fleet/gh-webhook-secret
    fn_endpoint:
      public: true
      verify: github_hmac_sha256
      verify_secret: fleet/gh-webhook-secret
      max_body_kb: 512
    fn_envelope: trimmed                     # decision 9

  agents-dlq:
    type: queue
    provider: aws
    machine: localhost
    queue_name: gh-agents-dlq
    queue_ordered: true
    queue_encrypted: true
    queue_retention_s: 1209600
    queue_is_dead_letter: true

  agents:
    type: queue
    provider: aws
    machine: localhost
    queue_name: gh-agents
    queue_ordered: true
    queue_dedup: message_id                  # X-GitHub-Delivery
    queue_ack_timeout_s: 180
    queue_consumer_timeout_s: 30
    queue_long_poll_s: 20
    queue_retention_s: 345600
    queue_encrypted: true
    queue_dead_letter: agents-dlq
    queue_max_deliveries: 5

  mq-events-dlq:
    type: queue
    provider: aws
    machine: localhost
    queue_name: gh-mq-events-dlq
    queue_ordered: true
    queue_encrypted: true
    queue_retention_s: 1209600
    queue_is_dead_letter: true

  mq-events:                                 # merge-queue events, ordered per repository (13 item 1)
    type: queue
    provider: aws
    machine: localhost
    queue_name: gh-mq-events
    queue_ordered: true
    queue_dedup: message_id
    queue_ack_timeout_s: 180
    queue_consumer_timeout_s: 30
    queue_long_poll_s: 20
    queue_retention_s: 345600
    queue_encrypted: true
    queue_dead_letter: mq-events-dlq
    queue_max_deliveries: 5

  router:
    type: workflow
    provider: aws
    machine: localhost
    wf_name: gh-webhook-router
    wf_class: durable                        # short | durable. durable, so an acknowledged start is a recorded execution: the receiver's 2xx rests on it
    wf_identity: router-id
    wf_log_sink: router-logs
    wf_tracing: true
    wf_release_channel: live
    wf_routes:                               # the routing table: one row per consumer; fan_out maps over the rows whose events match
                                             # an event with no PR (push-triggered checks, plain issue comments) is keyed by order_by_fallback
      - {consumer: agents,    queue: agents,    dead_letter: agents-dlq,    order_by: "repository#pr_number", order_by_fallback: repository, events: [pull_request, pull_request_review, check_run, check_suite, workflow_run, workflow_job, issue_comment]}
      - {consumer: mq-events, queue: mq-events, dead_letter: mq-events-dlq, order_by: repository,            events: [pull_request, pull_request_review, check_run, check_suite, push]}
    wf_start_at: route
    wf_steps:
      route:                                 # the renderer expands wf_routes at apply time: one choice branch per event, each with its static row list
        choice:
          - when: {path: $.event, in: [pull_request, pull_request_review, push, check_run, check_suite, workflow_run, workflow_job, issue_comment]}
            next: select
        default: drop
      select:                                # pass step; result is static per event (rendered from wf_routes), plus each row's key
        pass: {set: {consumers: "rows of wf_routes whose events include $.event, each with key = order_by rendered as {repository}#{pr_number}, or order_by_fallback rendered as {repository} when $.pr_number is absent"}}
        next: fan_out
      fan_out:
        map:
          over: $.consumers
          iterator: [to_consumer, to_dlq]    # both states live inside the map iterator; catch never leaves it
        end: true
      to_consumer:
        task: queue_send
        queue: $.item.queue
        timeout_s: 10
        ordering_key: $.item.key               # agents: repository#pr_number, or repository for an event with no PR (13 item 1); mq-events: repository
        dedup_id: $.delivery
        trace: $.traceparent
        retry: [{errors: [task_failed], interval_s: 1, max_attempts: 3, backoff: 2.0, jitter: full}]
        catch: [{errors: [all], next: to_dlq}]
      to_dlq: {task: queue_send, timeout_s: 10, queue: $.item.dead_letter, ordering_key: $.item.key, dedup_id: $.delivery, terminal_dead_letter: true, end: true}   # derives fj:isTerminalDeadLetterSend (N08). A key with a dead-lettered event is held by the puller (no later event for that key is consumed) until the redrive (C-07) delivers it, so per-PR order survives (C-04)
      drop: {succeed: true}

  receiver-id:
    type: service_identity
    provider: aws
    machine: localhost
    identity_name: gh-webhook-receiver
    identity_for: function                   # function | workflow | compute | consumer | merge
    identity_grants:
      - {to: router, verbs: [start]}
      - {to: receiver-logs, verbs: [write]}
      - {to: secret:fleet/gh-webhook-secret, verbs: [read]}
      - {to: tracing, verbs: [write]}

  router-id:                                 # the router is the only sender; each send grant names one queue
    type: service_identity
    provider: aws
    machine: localhost
    identity_name: gh-webhook-router
    identity_for: workflow
    identity_grants:
      - {to: agents, verbs: [send]}
      - {to: mq-events, verbs: [send]}
      - {to: agents-dlq, verbs: [send]}
      - {to: mq-events-dlq, verbs: [send]}
      - {to: router-logs, verbs: [write]}
      - {to: tracing, verbs: [write]}

  puller-id:                                 # lab host: pulls only, nothing listens on the lab network
    type: service_identity
    provider: aws
    machine: localhost
    identity_name: gh-lab-puller
    identity_for: consumer
    identity_grants:
      - {to: agents, verbs: [receive, delete, change_visibility]}
      - {to: mq-events, verbs: [receive, delete, change_visibility]}
      - {to: tracing, verbs: [write]}           # the lab collector exports as puller-id (Roles Anywhere, risk 17)

  merge-id:
    type: service_identity
    provider: aws
    machine: localhost
    identity_name: gh-merge
    identity_for: merge
    identity_grants:
      - {to: secret:fleet/gh-merge-app-key, verbs: [read]}   # 13.1 item 6: one reader
      - {to: mq-train, verbs: [start]}       # the lab-host controller starts trains as merge-id; mq-train is the merge_queue expansion (2.2)
      - {to: tracing, verbs: [write]}

  seat-id:
    type: service_identity
    provider: aws
    machine: localhost
    identity_name: fleet-seat
    identity_for: compute
    identity_grants:
      - {to: runner-images, verbs: [pull]}
      - {to: tracing, verbs: [write]}

  receiver-logs:
    type: log_sink
    provider: aws
    machine: localhost
    log_name: gh-webhook-receiver
    log_retention_days: 30

  router-logs:
    type: log_sink
    provider: aws
    machine: localhost
    log_name: gh-webhook-router
    log_retention_days: 30

  merges:
    type: merge_queue
    provider: aws
    machine: localhost
    mq_name: fleet-merge
    mq_repos: [paiml/aprender, paiml/forjar]   # 8 repos in production
    mq_events: mq-events                     # ordered queue fed by the router; no polling
    mq_workflow: mq-train                    # durable workflow, neutral form
    mq_identity: merge-id                    # App token with the merge role
    mq_merge_as: app                         # never the PR author
    mq_required_checks: [ci/test, ci/lint, ci/comply]
    mq_entry: {label: merge-queue, min_approvals: 1, receipt: prah-quorum, receipt_bound_to: head_sha, trailer: Pmat-Ticket}   # section 18, N23, C-25
    mq_priorities: [hotfix, normal]
    mq_hotfix_actors: [arbiter-cop, noahgift]  # 13 item 4: only these GitHub logins may set hotfix (the login of the operator)
    mq_batch_max: 8
    mq_speculation_depth: 2
    mq_bisect: parallel_prefix               # parallel_prefix | binary
    mq_check_timeout_s: 1800
    mq_flake_retries: 1
    mq_method: fast_forward_tested_commit

  runner-images:
    type: image_registry
    provider: aws
    machine: localhost
    registry_name: fleet/runner
    registry_immutable_tags: true
    registry_scan_on_push: true
    registry_lifecycle: {keep_last: 20, expire_untagged_days: 7}

  seats:
    type: compute_pool
    provider: aws
    machine: localhost
    pool_name: fleet-seat
    pool_pin_file: pins/runner.pin
    pool_image_key: image_digest             # any-registry/repo@sha256:...
    pool_machine_image_key: machine_image_id
    pool_capacity_class: interruptible
    pool_shapes_min: 10
    pool_zones: all
    pool_target: 4
    pool_stable_floor: 1
    pool_max_units: 6
    pool_max_usd_per_hour: 12.0
    pool_metadata_hardened: true
    pool_public_ip: false
    pool_identity: seat-id
    pool_owner: fleet-ci
    aws_pool_instance_types: [c7i.4xlarge, c7a.4xlarge, c6i.4xlarge, c6a.4xlarge, m7i.4xlarge, m7a.4xlarge, m6i.4xlarge, m6a.4xlarge, r7i.4xlarge, r6i.4xlarge]
```

Generator rules:
- **One binary, every provider.** Entry chosen by environment: Lambda Runtime API loop when `AWS_LAMBDA_RUNTIME_API` is set, otherwise HTTP on `PORT`. Handler code is shared.
- **Artifact per provider.** aws: deterministic zip with the single entry `bootstrap`, runtime `provided.al2023`, target `x86_64-unknown-linux-musl` or `aarch64-unknown-linux-musl`, ELF arch and static linkage checked. kubernetes and gcp: scratch OCI image of the same binary, by digest.
- **Trimmed envelope (decision 9).** The receiver forwards `{delivery, event, action, repository, installation, sender, pr_number, head_sha, base_ref, check ids, traceparent, body_sha256, received_at}`. `pr_number` extraction: `pull_request.number`; `issue.number` when `issue.pull_request` is set; `check_run.pull_requests[0].number` or `check_suite.pull_requests[0].number` when present; otherwise absent. An event without a PR number is a hint only: the agents consumer resolves the PR by `head_sha` and refetches its current state before acting, so its position relative to that PR's keyed events never changes an outcome (C-04 holds on PR state). Consumers refetch only what they need, with conditional requests. The receiver verifies `X-Hub-Signature-256` with a constant-time compare BEFORE parsing or queueing anything (no valid signature: 401, nothing queued), rejects bodies over `max_body_kb`, and answers 2xx only after the router start is acknowledged (a durable enqueue); any earlier failure answers 5xx so GitHub records a failed delivery for W26 to re-request. Replay: the FIFO dedup window (5 minutes) is only the first filter. GitHub signatures carry no timestamp, so the lab puller keeps a seen-delivery journal (delivery id and body_sha256, no expiry, compacted, on the lab host) and drops an event whose delivery id OR signed body digest was already seen. An entry is written when the consumer deletes the message (done), never on receipt, so a dead-lettered message redriven by C-07 is still consumed and drops any id it has already applied; C-06 "replayed ids dropped" binds to that journal, not to the FIFO window.
- **Workflow.** Neutral step set equals what every renderer and our runner support: task, choice, pass, wait, succeed, fail, map, retry, catch; typed tasks `queue_send`, `function_invoke`, `workflow_start`, `wait_for_callback`, `pool_scale`, `pool_set_release`, `provider_call`.
- **Identity.** Grants are the normal path; raw provider policy is an override and goes through the wildcard shapes. `tracing` is the one built-in grant target: the provider's trace sink (X-Ray on aws), write only. Every other grant target is a declared resource or a `secret:` name.

### 2.2 The aws rendering (produced by expansion)

| Neutral | aws rendering |
|---|---|
| `function` | `lambda_function` (`lambda_runtime: provided.al2023`, `lambda_handler: bootstrap`, `lambda_arch`, `lambda_tracing: active`, `lambda_alias`, `lambda_keep_versions`, `lambda_reserved_concurrency`, collector extension layer) |
| `fn_endpoint` | `lambda_url`: `public: true` renders `url_auth: none` with `url_verify: github_hmac_sha256` (N01); `public: false` renders `url_auth: AWS_IAM` and is never unauthenticated; `url_qualifier: live` |
| `queue` | `sqs_queue` (`sqs_fifo`, `sqs_dedup`, `sqs_visibility_timeout_s`, `sqs_receive_wait_s`, `sqs_sse`, `sqs_dlq`, `sqs_max_receive`, redrive allow policy) |
| `workflow` | `state_machine` (`express` for `short`, `standard` for `durable`; Amazon States Language as canonical JSON; version plus alias) |
| workflow trigger | `event_rule` |
| `service_identity` | `iam_role` (trust by `identity_for`; inline policy with exact actions and ARNs) |
| `log_sink` | `log_group` |
| `merge_queue` | `sqs_queue` (events, ordered by repository) + `state_machine` (standard) + `lambda_function`s from `examples/merge-queue` + `iam_role`; the controller and its journal run on the lab host as a consumer (8.1), not in the account |
| `image_registry` | `ecr_repository` |
| `compute_pool` | `ec2_launch_template` (immutable versions, IMDSv2 required, hop limit 1, no public IP, ids from pin) + `ec2_fleet` (`instant`, `price-capacity-optimized`, 10 or more types, all AZs, on-demand floor 1, caps) |

### 2.3 Provider mapping

| Neutral | aws | kubernetes | gcp | local |
|---|---|---|---|---|
| `function` | Lambda, zip `bootstrap` | Deployment + Service, scratch image | Cloud Run | Process under our runtime |
| `fn_endpoint` | Function URL | Ingress or Gateway route | Cloud Run URL | 127.0.0.1 listener |
| `queue` | SQS FIFO + DLQ | NATS JetStream, or the cloud queue on EKS / GKE | Pub/Sub, ordering key, dead-letter topic | Our queue |
| `workflow` | Step Functions | Our runner as a pod | Google Workflows | Our runner in-process |
| `merge_queue` | Queue + workflow + functions | Queue + runner pod + Deployment | Pub/Sub + Workflows + Cloud Run | All local, fake GitHub |
| `compute_pool` | Launch template + fleet | Lab: fixed nodes. Cloud: spot or preemptible node pool. Units are ephemeral runner pods. | Instance template + regional MIG, Spot | Local processes |
| `image_registry` | ECR | Any OCI registry (lab choice not measured) | Artifact Registry | Local OCI layout |
| `service_identity` | IAM role | ServiceAccount + Role + RoleBinding; IRSA or Workload Identity | Service account + bindings | Declared grants checked |
| `log_sink` | Log group | Collector logs pipeline | Log bucket | JSONL with retention sweep |

### 2.4 Kubernetes decisions

| Question | Decision | Why |
|---|---|---|
| Runner pods | **Own controller, in the Actions Runner Controller shape** (one ephemeral pod per job, just-in-time config, pod deleted after) | Driven by `workflow_job` events from the webhook queue, so no GitHub polling. Reuses `RunnerApi::mint_jit` and the pool contracts. No Helm or third-party CRDs. Cost: we own a controller. ARC itself was not evaluated here. |
| Workflow engine | **Our runner as a pod**, durable journal. Not Argo. | One replay format and one contract set on every provider. |
| Queue | **NATS JetStream** on lab hardware; JetStream or the cloud queue on EKS / GKE | Lab has no cloud queue. Gaps in section 13. |
| Apply and drift | Rendered manifests, **server-side apply** under field manager `forjar`, drift read back from the API server for owned fields | As instructed. Client starts on `ureq`; a Kubernetes client crate is a later choice, not measured. |
| Capacity | Lab nodes fixed (`pool_capacity_class: none`); cloud node pools spot or preemptible with a stable floor | Same neutral fields. |

## 3. (b) Plan to RDF, and SHACL

### 3.1 Graphs

| Graph | Built from | Prefix |
|---|---|---|
| Author | Neutral YAML after defaults | `fj:` `<https://paiml.com/ns/forjar#>` (proposed) |
| Plan | `ExecutionPlan`: `fj:Plan`, `fj:change` with `fj:resource`, `fj:machine`, `fj:action`, before and after values | `fj:` |
| Rendered | ASL, IAM JSON, launch template, fleet request, Kubernetes manifests, Workflows source; each node has `fj:renders` to its neutral node | `aws:`, `k8s:`, `gcp:` |
| Observed | API read-back, same mapping code as the rendered graph | same classes, `fj:observed true` |

Rules: resource `<urn:forjar:{config}:{id}>`; one class per neutral type; scalars as literals; references as IRI edges; grants and workflow steps as nodes. JSON renderings map generically (object to node, key to predicate, array to repeated triples). SHACL core compares properties on one node only, so the planner materialises derived facts (`fj:minAckSeconds`, `fj:shapeCount`, `fj:reachesRollback`, `fj:eventsQueueOrdered`, `k8s:namespaceHasNetworkPolicy`). Output: sorted N-Triples, BLAKE3-sealed with the plan. Command: `forjar plan --rdf <dir>`.

### 3.2 Validator
In-house SHACL-core subset: `targetClass`, property paths (predicate, sequence, inverse), `minCount`, `maxCount`, `hasValue`, `in`, `pattern`, `datatype`, `minInclusive`, `maxInclusive`, `lessThanOrEquals`, `node`, `not`, `or`, `class`. No SHACL-SPARQL. Existing Rust SHACL crates: fit not measured. Violations become `PolicyViolation`, severity `Error`. No skip flag.

### 3.3 Neutral shapes (`shapes/neutral.ttl`)

```turtle
fj:N01_PublicEndpointVerified a sh:NodeShape ; sh:targetClass fj:Endpoint ;
  sh:or ( [ sh:property [ sh:path fj:public ; sh:hasValue false ] ]
          [ sh:property [ sh:path fj:verify ; sh:hasValue "github_hmac_sha256" ; sh:minCount 1 ] ;
            sh:property [ sh:path fj:verifySecret ; sh:minCount 1 ] ] ) .

fj:N02_QueueHasDeadLetter a sh:NodeShape ; sh:targetClass fj:Queue ;
  sh:or ( [ sh:property [ sh:path fj:isDeadLetter ; sh:hasValue true ] ]
          [ sh:property [ sh:path fj:deadLetter ; sh:minCount 1 ; sh:class fj:Queue ] ;
            sh:property [ sh:path fj:maxDeliveries ; sh:minInclusive 2 ; sh:maxInclusive 10 ] ] ) .

fj:N03_GrantIsSpecific a sh:NodeShape ; sh:targetClass fj:Grant ;
  sh:property [ sh:path fj:verb ; sh:minCount 1 ;
                sh:in ( "read" "write" "send" "receive" "start" "invoke" "pull" "push" "scale" "set_release" "merge" "delete" "change_visibility" ) ] ;
  sh:property [ sh:path fj:target ; sh:minCount 1 ; sh:maxCount 1 ; sh:pattern "^[^*]+$" ] .

fj:N04_FunctionTraced a sh:NodeShape ; sh:targetClass fj:Function ;
  sh:property [ sh:path fj:tracing ; sh:hasValue true ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:logSink ; sh:minCount 1 ; sh:class fj:LogSink ] ;
  sh:property [ sh:path fj:identity ; sh:minCount 1 ; sh:class fj:ServiceIdentity ] .

fj:N05_AckCoversHandler a sh:NodeShape ; sh:targetClass fj:Queue ;
  sh:property [ sh:path fj:minAckSeconds ; sh:lessThanOrEquals fj:ackTimeoutSeconds ] .   # 6 x consumer timeout

fj:N06_LogRetention a sh:NodeShape ; sh:targetClass fj:LogSink ;
  sh:property [ sh:path fj:retentionDays ; sh:minCount 1 ; sh:minInclusive 1 ; sh:maxInclusive 365 ] .

fj:N07_ReleaseChannel a sh:NodeShape ; sh:targetClass fj:Function , fj:Workflow ;
  sh:property [ sh:path fj:releaseChannel ; sh:minCount 1 ] .

fj:N08_StepHandlesFailure a sh:NodeShape ; sh:targetClass fj:TaskStep ;
  sh:or ( [ sh:property [ sh:path fj:isTerminalDeadLetterSend ; sh:hasValue true ] ]
          [ sh:property [ sh:path fj:hasCatch ; sh:hasValue true ] ;
            sh:property [ sh:path fj:hasRetry ; sh:hasValue true ] ] ) .

fj:N09_QueueEncryptedLongPoll a sh:NodeShape ; sh:targetClass fj:Queue ;
  sh:property [ sh:path fj:encrypted ; sh:hasValue true ] ;
  sh:property [ sh:path fj:longPollSeconds ; sh:minInclusive 1 ] .

fj:N10_WorkflowObservable a sh:NodeShape ; sh:targetClass fj:Workflow ;
  sh:property [ sh:path fj:logSink ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:tracing ; sh:hasValue true ] .

fj:N11_EndpointAnswersInTime a sh:NodeShape ; sh:targetClass fj:Function ;
  sh:or ( [ sh:property [ sh:path fj:endpoint ; sh:maxCount 0 ] ]
          [ sh:property [ sh:path fj:timeoutSeconds ; sh:maxInclusive 10 ] ;
            sh:property [ sh:path fj:envelope ; sh:hasValue "trimmed" ] ] ) .

fj:N12_ImageByDigest a sh:NodeShape ; sh:targetClass fj:ImageRef ;
  sh:property [ sh:path fj:ref ; sh:pattern "@sha256:[0-9a-f]{64}$" ] .

fj:N13_PoolHardened a sh:NodeShape ; sh:targetClass fj:ComputePool ;
  sh:property [ sh:path fj:metadataHardened ; sh:hasValue true ] ;
  sh:property [ sh:path fj:publicIp ; sh:hasValue false ] ;
  sh:property [ sh:path fj:pinFile ; sh:minCount 1 ] .

fj:N14_PoolDiversified a sh:NodeShape ; sh:targetClass fj:ComputePool ;
  sh:or ( [ sh:property [ sh:path fj:capacityClass ; sh:hasValue "none" ] ]
          [ sh:property [ sh:path fj:shapeCount ; sh:minInclusive 10 ] ;
            sh:property [ sh:path fj:zones ; sh:hasValue "all" ] ;
            sh:property [ sh:path fj:stableFloor ; sh:hasValue 1 ] ] ) .

fj:N15_PoolCapped a sh:NodeShape ; sh:targetClass fj:ComputePool ;
  sh:property [ sh:path fj:maxUnits ; sh:minCount 1 ; sh:minInclusive 1 ] ;
  sh:property [ sh:path fj:maxUsdPerHour ; sh:minCount 1 ] .

fj:N16_RegistryImmutable a sh:NodeShape ; sh:targetClass fj:ImageRegistry ;
  sh:property [ sh:path fj:immutableTags ; sh:hasValue true ] ;
  sh:property [ sh:path fj:lifecycle ; sh:minCount 1 ] .

fj:N17_LifecycleHasCanaryAndRollback a sh:NodeShape ; sh:targetClass fj:Workflow ;
  sh:or ( [ sh:property [ sh:path fj:role ; sh:maxCount 0 ] ]
          [ sh:property [ sh:path fj:promoteOnlyAfterCanary ; sh:hasValue true ] ;
            sh:property [ sh:path fj:reachesRollback ; sh:hasValue true ] ] ) .

fj:N18_MqRequiredChecksDeclared a sh:NodeShape ; sh:targetClass fj:MergeQueue ;
  sh:property [ sh:path fj:requiredCheck ; sh:minCount 1 ; sh:pattern "^\\S+$" ] ;
  sh:property [ sh:path fj:checkTimeoutSeconds ; sh:minCount 1 ; sh:maxInclusive 7200 ] .

fj:N19_MqBatchCapped a sh:NodeShape ; sh:targetClass fj:MergeQueue ;
  sh:property [ sh:path fj:batchMax ; sh:minCount 1 ; sh:minInclusive 1 ; sh:maxInclusive 16 ] ;
  sh:property [ sh:path fj:speculationDepth ; sh:minInclusive 1 ; sh:maxInclusive 4 ] ;
  sh:property [ sh:path fj:bisect ; sh:in ( "parallel_prefix" "binary" ) ; sh:minCount 1 ] .

fj:N20_MqMergeIdentityNotAuthor a sh:NodeShape ; sh:targetClass fj:MergeQueue ;
  sh:property [ sh:path fj:mergeAs ; sh:hasValue "app" ; sh:minCount 1 ] ;
  sh:property [ sh:path ( fj:identity fj:identityFor ) ; sh:hasValue "merge" ] ;
  sh:property [ sh:path fj:method ; sh:hasValue "fast_forward_tested_commit" ] .

fj:N21_MqEventFedNoPolling a sh:NodeShape ; sh:targetClass fj:MergeQueue ;
  sh:property [ sh:path fj:events ; sh:minCount 1 ; sh:class fj:Queue ] ;
  sh:property [ sh:path fj:eventsQueueOrdered ; sh:hasValue true ] ;
  sh:property [ sh:path fj:pollIntervalSeconds ; sh:maxCount 0 ] .

fj:N22_MqHotfixActorsBounded a sh:NodeShape ; sh:targetClass fj:MergeQueue ;
  sh:property [ sh:path fj:priorities ; sh:in ( "hotfix" "normal" ) ] ;
  sh:property [ sh:path fj:hotfixActors ; sh:minCount 1 ; sh:in ( "arbiter-cop" "noahgift" ) ] .

fj:N23_MqEntryReceiptBound a sh:NodeShape ; sh:targetClass fj:MergeQueue ;
  sh:property [ sh:path fj:entryReceipt ; sh:hasValue "prah-quorum" ] ;
  sh:property [ sh:path fj:entryReceiptBoundTo ; sh:hasValue "head_sha" ] ;
  sh:property [ sh:path fj:entryTrailer ; sh:hasValue "Pmat-Ticket" ] .
```

### 3.4 Provider-specific shapes

| Id | Rendering | Rejects |
|---|---|---|
| A01 | IAM policy JSON | `*` in `Action` or `Resource`, except the two X-Ray write actions AWS accepts only on `*` |
| A02 | Lambda config | Runtime not `provided.al2023`, handler not `bootstrap`, tracing not active, URL not bound to an alias, extension layer not pinned to a version |
| A03 | SQS attributes | Missing redrive or redrive allow policy; ordered queue not FIFO |
| A04 | Launch template | `HttpTokens` not `required`, hop limit above 1, public IP, AMI id not from the pin |
| A05 | Fleet request | Not `instant`, not `price-capacity-optimized`, fewer than 10 overrides, no max total price |
| A06 | ASL JSON | Task without timeout; state outside the supported set |
| K01 | Pod spec | Privileged, privilege escalation allowed, host network, host path |
| K02 | Pod spec | `runAsNonRoot` not true or `runAsUser` not 1001 |
| K03 | Container | Missing CPU or memory requests or limits |
| K04 | Container | Image not by digest |
| K05 | Namespace | No NetworkPolicy selecting the workload; no default-deny |
| K06 | ServiceAccount, Role | Wildcard verbs or resources; token automount without declared identity |
| G01 | Service account bindings | Primitive roles; project-scope bindings where resource scope exists |
| G02 | Instance template, MIG | External IP; not Spot where interruptible is declared; image not from pin |

K02 checks the declared security context only, not the image contents (see 8.3).

## 4. (c) pv behaviour contracts, provider-neutral

One YAML per contract in `contracts/neutral/`. Stated on the neutral model; checked on the local provider at build, on the deployed provider at canary, on spans at runtime.

| Id | Type | Proves | Build-time check | Canary / runtime check |
|---|---|---|---|---|
| C-01 retries bounded | `bound`, `termination` | Attempts at most `max_attempts`; total wait below the step timeout | Kani on backoff; property test over generated workflows | Runtime: retry spans per step |
| C-02 idempotent consumer | `idempotency` | Handling one message id k times equals once | Property test, duplicates and reorders | Canary: same delivery twice, one effect |
| C-03 no loss | `conservation` | Every accepted message ends acknowledged after success or dead-lettered | Property test with crashes and ack expiry; `pv tla` model (behaviour not measured) | Canary: N in equals handled plus dead-lettered. Runtime: accepted spans with no terminal span |
| C-04 ordering per key | `ordering` | Within a key, delivery follows send order; next waits for previous | Property test, two consumers | Runtime: sequence numbers per key |
| C-05 ack covers handler | `invariant` | `ack_timeout >= 6 x consumer_timeout`; no message in two handlers at once | Kani on the inequality; virtual-clock test | Runtime: overlapping or over-long handler spans |
| C-06 signature gate | `precondition`, `soundness` | Nothing reaches the router without a matching HMAC over the raw body; constant-time compare; replayed ids dropped | Property test from fixtures: any one-bit change gives 401; Kani on compare | Canary: unsigned and tampered requests rejected |
| C-07 redrive roundtrip | `roundtrip` | Replay returns each dead-lettered message once, bytes unchanged | Property test on the local queue | Canary: poison message dead-letters, replay returns it |
| C-08 trace continuity | `invariant` | One W3C trace id from receive through queue to consumer | Local end to end, three spans one id | Canary, runtime: orphan spans |
| C-09 apply idempotent, pointer last | `idempotency`, `state_machine` | Second apply makes zero writes; channel never points at an unchecked revision | Fake API log under failure injection | Post-apply: re-plan shows no change |
| C-10 pool cap | `bound` | Live plus requested units never exceed `max_units`; cost never exceeds the cap | Property test on the lifecycle workflow | Runtime: unit count from pool spans |
| C-11 rollback target | `invariant` | Rollback selects the newest canary-passed release; with none, fails closed | Property test over release histories | Canary: forced failure lands on prior release |
| C-12 drain before terminate | `ordering` | Stop accepting, ship evidence, then terminate; failed ship terminates nothing | Property test over interruption timings | Runtime: span order per unit |
| C-13 render equivalence | `equivalence` | Same input and task results give the same step history under our runner and the provider rendering | Golden scenarios; renderer tests | Canary: scenarios on the deployed workflow |
| C-14 merge only tested SHA | `invariant`, `soundness` | The commit the base branch is moved to is byte-identical to a commit on which every required check passed | Property test on a model GitHub: for every ref update, `tested_sha == new_base_sha` and all required checks green on it | Canary on a sandbox repo. Runtime: merge span carries both SHAs; mismatch is an andon |
| C-15 FIFO within priority | `ordering` | Among PRs of one repo and one priority, merge order equals enqueue order, except PRs ejected as culprits or re-queued by C-18 | Property test over arrival schedules | Runtime: enqueue and merge sequence numbers |
| C-16 bisect terminates and isolates | `termination`, `completeness` | For a red batch of size b with deterministic checks, bisect finishes in at most b-1 runs (parallel prefix) or `ceil(log2 b)` rounds per culprit (binary), ejects exactly the first failing PR, and re-queues the rest in order | Property test over all culprit positions for b in 1..=16; Kani bound on rounds | Canary: seeded failing PR at each position in a sandbox batch |
| C-17 no PR lost or merged twice | `conservation` | Every queued PR ends in exactly one of merged once, ejected with a reason, or still queued; under duplicate, late and reordered events | Property test with event duplication and controller crash-restart | Runtime: per-PR terminal span count |
| C-18 head moved means re-test | `invariant` | If the base head or any batch PR head changes after the batch commit was built, that result is discarded and the batch is rebuilt and re-tested | Property test injecting `push` and `synchronize` events at every step | Runtime: merge span base parent equals the head observed at merge time |

`metadata.references` is required by the schema. Whether non-paper references pass validation: not measured.

## 5. (d) Local runtime

### 5.1 Same binary
- aws mode: `forjar local function --resource receiver` runs a Lambda Runtime API emulator on 127.0.0.1 (`/2018-06-01/runtime/invocation/next`, `/response`, `/error`), sets `AWS_LAMBDA_RUNTIME_API` and the declared environment, and spawns the artifact whose hash is in the plan. A front listener converts HTTP into a function URL (payload format 2.0) event.
- HTTP mode: same binary with `PORT`.
- `forjar local function invoke --fixture <name>` feeds a shipped fixture (section 6.3).
- Declared timeout and memory enforced. Queues and workflows reached through endpoint environment variables.

### 5.2 Local queue (ours)
- Core: pure state machine `(state, command, now) -> (state, events)` with injected clock: ack timeout, long poll, delivery count, dead-letter, ordering-key lock, dedup window, retention, replay.
- Fronts: SQS JSON protocol subset (`SendMessage`, `SendMessageBatch`, `ReceiveMessage`, `DeleteMessage`, `ChangeMessageVisibility`, `GetQueueAttributes`, `GetQueueUrl`, `StartMessageMoveTask`, `ListMessageMoveTasks`). Pub/Sub and NATS fronts optional later; the neutral `QueueApi` trait is the contract.
- Unknown actions error. JSONL journal under `state/local/queues/`.
- Every local listener (Runtime API emulator, SQS front, HTTP mode) binds 127.0.0.1 only; a non-loopback bind address is refused at start. The webhook path opens no inbound port on the lab network, and nothing on the lab network is reachable from the internet (lane ruling, 3 Dec). W and M open no listener on the lab network at all; whether the K set may (JetStream, Ingress) is decided at the go after M10 (risk 17).
- One conformance suite: local core, and gated against SQS, JetStream, Pub/Sub.

### 5.3 Local workflow runner (ours)
- Interprets the neutral workflow model; the same runner later runs as a pod.
- Task adapters per provider behind one trait. Virtual clock. Fault injection by step and error.
- `forjar local workflow run`, `forjar local workflow replay --history <file>`; `forjar provider workflow-history` converts a real execution to the neutral history format.

### 5.4 Tracing (decision 10)
- W3C trace context everywhere; trace ids generated in the time-prefixed form X-Ray accepts.
- `traceparent` in the envelope and as a message attribute; on aws `AWSTraceHeader` is set from the same id.
- Lambda function: OpenTelemetry Collector as a Lambda extension (pinned layer version), exporting outbound to X-Ray. Decision 10 places the collector on the lab host for lab-side spans; functions cannot reach it (it accepts nothing from outside the host), so in the account the extension is the collector and both export to the same X-Ray store (one trace id, C-08). Author to confirm this reading of decision 10.
- Lab host: OpenTelemetry Collector receiving OTLP on 127.0.0.1 only from the consumer, merge queue and forjar (all on the same host), forwarding outbound to X-Ray. No OTLP port on the lab network. Result: one trace, one store, in AWS.
- Local: the same collector config with file and OTLP outputs. gcp later: exporter swapped to Cloud Trace.
- forjar itself: 128-bit ids, `traceparent`, `ureq` instead of the `curl` spawn.

## 6. Build and local tooling: what we take from cargo-lambda

cargo-lambda facts below are from general knowledge; licence, crate layout and metadata keys are to verify in W07.

### 6.1 Adopt

| Item | Decision |
|---|---|
| Cross-compile | `cargo zigbuild` for both targets. Zig and cargo-zigbuild are pinned by forjar: Zig as a checksummed tarball resource, cargo-zigbuild through the `package` resource's `cargo` provider at an exact version. Pins are in the plan hash, so a toolchain change is a visible diff. |
| Local emulator | `cargo-lambda-watch` (MIT) is the reference for `forjar local function`. Embed it as a crate only if it is published as a library with a stable API and passes `cargo deny` (not measured); otherwise re-implement the three Runtime API endpoints, which W15 already sizes. Either way the interface is provider-neutral: the emulator is one entry adapter beside HTTP mode. |
| Event fixtures | `fixtures/events/`: GitHub webhooks (`pull_request` opened, synchronize, labeled, closed; `pull_request_review`; `push`; `check_run`; `check_suite`; `workflow_run`; `workflow_job`; `issue_comment`), an SQS receive batch, a Pub/Sub push envelope. Each has headers, raw body and a signing helper with a test secret. The same files drive `forjar local function invoke --fixture` and seed the pv property tests (C-02, C-06, C-14 to C-18 mutate from them). |
| Scaffolding | `forjar new function <name>`: crate with dual entry adapter, neutral YAML (function, identity, log sink, optional queue and dead-letter), shapes gate, contract stubs bound to the handler, fixtures, `make` targets. A fresh scaffold passes stages 1 to 3 unchanged. |
| Collector extension | `fn_collector: sidecar` renders the collector as a Lambda extension on aws and as a sidecar container on kubernetes. Cold-start cost: not measured. |

### 6.2 Single source of truth
forjar YAML is the only source for memory, timeout, architecture, environment and identity. If the crate's `Cargo.toml` has `[package.metadata.lambda]`, stage 1 compares every overlapping key and fails on disagreement, naming both values. forjar never reads configuration from it.

### 6.3 Reject

| Item | Why |
|---|---|
| `cargo lambda deploy` | No drift detection, no pointer-last (alias-last) release, no policy gate, no identity derivation, no RDF plan. It would be a second deploy path outside the enforcement chain. A lint in stage 1 fails if a Makefile or CI file invokes it. |
| `cargo lambda build` as the build entry | Thin wrapper over zigbuild; we call `cargo zigbuild` directly so the pin and command are in the plan. |

## 7. (e) Drift detection and rollback

Neutral model: `function`, `workflow`, `compute_pool` have immutable revisions and a release channel pointer. Apply creates a revision, checks it, then moves the pointer last. Rollback moves it back.

| Neutral | aws read / pointer | kubernetes read / pointer | gcp read / pointer |
|---|---|---|---|
| `function` | `GetFunctionConfiguration`, `CodeSha256`, layers, `GetAlias` / alias to version | Deployment and pod template digest / digest in Deployment | Service and revision / traffic to revision |
| `fn_endpoint` | `GetFunctionUrlConfig`, resource policy | Ingress or route | Service ingress settings |
| `queue` | `GetQueueAttributes` | Stream and consumer info | Topic and subscription |
| `workflow` | `DescribeStateMachine` definition hash, alias / alias to version | Runner ConfigMap hash / active definition pointer | Workflow revision / pinned revision |
| `merge_queue` | Its queue, workflow, functions and identity as above; plus GitHub branch protection read (required checks, App on the bypass list) | Same | Same |
| `service_identity` | Trust, inline policies, attached list empty | ServiceAccount, Role, RoleBinding, annotations | Service account and bindings |
| `log_sink` | Retention | Collector config | Log bucket retention |
| `compute_pool` | Launch template versions and default / default version | Node pool, runner pod template / template digest | Instance template and MIG / MIG template |
| `image_registry` | Repository settings, lifecycle policy | Registry API | Repository settings |

Rules: drift from API reads only; unmanaged extras on an owned object are drift; a failed read blocks apply; the observed graph is re-checked with the same shapes after every apply; queue and registry deletion refused; `forjar provider rollback --resource <id>` added in W19 (existing `forjar rollback` semantics not measured).

## 8. Merge queue and spot lifecycle on the neutral layer

### 8.1 Merge queue (`merge_queue`, second to ship)

Inputs: webhook events only, through the router to an ordered queue keyed by repository. No polling (N21).

| Event | Effect |
|---|---|
| `pull_request` labeled / `pull_request_review` approved (entry rule met) | enqueue at its priority |
| `pull_request` synchronize, unlabeled, closed | eject or re-queue; invalidate any batch containing it (C-18) |
| `push` to the base branch by anyone else | invalidate in-flight batches for that repo (C-18) |
| `check_suite` / `check_run` / `workflow_run` completed on a batch commit | complete the matching `wait_for_callback` |

Train workflow (`wf_class: durable`, one run per batch, written once in neutral form):

| Step | Action |
|---|---|
| form | Take up to `mq_batch_max` PRs in priority then FIFO order. At form time refetch each PR: exclude it unless its receipt is valid for its current head (N23, C-25) and its effective priority is valid. Effective priority is hotfix only when the actor of the latest `labeled` event for `hotfix` is in `mq_hotfix_actors`; otherwise normal, on every enqueue, re-queue and refetch. Build the batch commit: current base head plus each PR merged in order. Push it to `mq/<repo>/<n>` using the App token (the M02 model's fake token until M08 creates the real App). |
| speculate | Up to `mq_speculation_depth` batches in flight; batch k is built on batch k-1's commit. |
| test | Required checks run on the exact batch commit. `wait_for_callback` per required check, with `mq_check_timeout_s`. |
| green | Verify base head is still the batch's parent, then fast-forward the base ref to the tested commit (the merged SHA is the tested SHA). Close or mark the PRs; report. |
| red | Bisect. `parallel_prefix`: build and test the b-1 proper prefixes at once; the shortest red prefix names the culprit. `binary`: halve per round. Eject the culprit with the failing check linked; re-queue the rest at the front in original order; discard speculative batches built on it. |
| flaky | A red check is retried `mq_flake_retries` times on the same commit before bisect. |
| head moved | Discard results, rebuild, re-test. |

Identity: merges are done by a GitHub App installation token held by the `merge` service identity (secret by name, read grant only). The App is on the branch protection bypass list; PR authors and agents cannot push to the base. State: event-sourced from the ordered queue into a journal on the controller. The controller is the merge-queue consumer process on the lab host (it pulls `mq-events` as `puller-id`); the journal is an append-only file there, and the durable workflow holds per-batch state. One train per repository: each repo in `mq_repos` has its own priority queue, its own base head and its own `mq/<repo>/<n>` refs; batches never span repos. Hotfix: the controller accepts `priority: hotfix` only when the labelling actor is in `mq_hotfix_actors` (arbiter-cop, the operator); anyone else is queued as normal and the attempt is logged (N22). A neutral state store type is deliberately not added (risk 9).

Prior art: aprender's MQ4 batch merge train with bisect on red (PR 7646, per the brief; not read). Port its logic into `examples/merge-queue` and bind C-14 to C-18 to it, instead of writing a second algorithm.

### 8.2 Merge queue throughput: 20 merged per hour per repo, 8 repos

Target: 20 x 8 = 160 merges per hour.

Symbols: T = wall time of required checks on one commit; f = probability a PR fails in the batch; b = batch size; d = speculation depth. T and f are **not measured**; the table is arithmetic on stated assumptions (T = 15 min, f = 5%).

Formulas:
- P(batch green) = (1 - f)^b
- Expected merged per batch = b(1 - f), approximately
- Sequential binary bisect: time per batch = T x (1 + (1 - P) x ceil(log2 b)); runs per batch the same count
- Parallel prefix bisect: time per batch = T x (1 + (1 - P)); runs per batch = 1 + (1 - P) x (b - 1)
- Per-repo throughput = d x merged per batch x 60 / time per batch (upper bound; speculation loses work when an earlier batch is red)

| Configuration (T = 15, f = 5%) | P green | Time per batch | Merges / hour / repo, d = 1 | CI runs per merge | Meets 20? |
|---|---|---|---|---|---|
| No batching (b = 1) | 0.95 | 15 min | 3.8 | 1.00 | No |
| b = 5, binary bisect | 0.774 | 25.2 min | 11.3 | 0.35 | No |
| b = 8, binary bisect | 0.663 | 30.1 min | 15.1 | 0.26 | No |
| b = 10, binary bisect | 0.599 | 39.1 min | 14.6 | 0.27 | No |
| b = 8, parallel prefix | 0.663 | 20.0 min | 22.7 | 0.44 | Yes |
| b = 8, binary, d = 2 | 0.663 | 30.1 min | up to 30 | 0.26 or more | Yes, if earlier batches stay green |

Reading:
- At these assumptions the target needs batching plus either parallel-prefix bisect or speculation. The YAML default is b = 8, depth 2, parallel prefix.
- If T is 10 minutes, b = 8 with plain binary bisect reaches about 22.7 per hour.
- Fleet CI load at 160 merges per hour and 0.44 runs per merge is about 70 runs per hour, or about 18 concurrent runs at T = 15, against 160 runs per hour and 40 concurrent without batching. Seats per run: not measured.
- GitHub API use is a few calls per merged PR plus one branch per batch; refetches after trimmed envelopes add to it. Budget against the App's hourly limit: to measure in M10.
- First task of M01: measure T and f per repo from existing CI history and recompute this table.

### 8.3 Spot lifecycle workflow (third to ship; `wf_class: durable`, role `pool-lifecycle`)

| Step | Neutral action | On failure |
|---|---|---|
| launch | `pool_scale` to target with the candidate release, after the cap check | rollback |
| wait_runners_online | `function_invoke` runner-probe, bounded retries | rollback |
| canary | `map` over 8 repos: dispatch canary workflow, `wait_for_callback` completed by the `workflow_run` event. Pass only on 8 of 8. | rollback |
| promote | `pool_set_release` to the candidate; record canary-passed | rollback |
| drain (separate run, on interruption notice) | stop accepting, ship evidence, deregister, terminate, top up | alarm; nothing terminated if ship fails |
| rollback | `pool_set_release` to newest canary-passed; drain candidate units | fail closed, alarm |

Rendered to Step Functions ASL now, Google Workflows later, or run by our runner anywhere. On aws: `pool_scale` is `CreateFleet`; `pool_set_release` is the launch template default version; the notice is the 2-minute spot interruption warning. A machine image has no content digest, so "by digest" means machine image id and OCI digest both come from the pin file. An `instant` fleet does not replace interrupted boxes; the workflow tops up. Spend cap is two-layer: request max total price plus the forjar re-count by owner tag (existing `plan_launch` rule). This replaces the shell keeper (7,600 lines per the brief).

What this does and does not fix:

| Defect | Fixed |
|---|---|
| Capacity misses on one type or zone | Yes: 10 or more shapes, all zones, stable floor of 1 |
| Unbounded spend, duplicate boxes on retry | Yes: N15, C-10, client tokens |
| Mutable launch config, image by tag, weak metadata service, public IP | Yes: N12, N13, A04 |
| Bad image promoted fleet-wide | Yes for promotion: canary 8 of 8; rollback is one pointer move (C-11) |
| Untestable keeper, silent failures | Yes: one workflow, local replay |
| Lost work on interruption | Partly: ordered drain, evidence kept; a job running at the notice still fails |
| **Runner image contents (uid, tools, externals)** | **No.** The canary detects a bad image and K02 checks the declared uid; nothing here corrects the image. |
| **GitHub runner registration and labels** | **No.** `RunnerApi` and just-in-time registration are unchanged; the workflow only observes runners online. |
| **Tests that fail on busy seats** | **No.** Test isolation and seat contention are outside provisioning. The merge queue lowers CI load (8.2) but does not make such tests correct, and a flaky test costs it a bisect. |

## 9. Enforcement chain: one chain, every neutral resource, every provider, and locally

| Stage | Artifact checked | Shapes or contracts | What blocks | Falsifier | Local command |
|---|---|---|---|---|---|
| 1 Author | Neutral YAML as author graph; neutral plan graph; Cargo metadata agreement; no `cargo lambda deploy` | N01 to N23 | `forjar validate`, `forjar plan` exit non-zero | One bad YAML per shape rejected with its id; a disagreeing `[package.metadata.lambda]` rejected | `forjar validate --shapes` |
| 2 Render | Each rendering: ASL, IAM JSON, launch template, fleet request, Kubernetes manifests, Workflows source | A01 to A06, K01 to K06, G01, G02; C-13 renderer tests | Render fails; no plan sealed | Hand-edited renderings (wildcard action, privileged pod, tag image) rejected; a renderer mutation that drops a catch is caught | `forjar plan --rendered --provider <p> --shapes` |
| 3 Build | Function binaries, merge queue code, runner image, forjar handlers | C-01, C-02, C-04, C-05, C-06, C-07, C-09, C-10, C-11, C-12, C-14, C-15, C-16, C-17, C-18 as property tests (seeded from fixtures) and Kani harnesses; mutation testing | Build gate fails on a failing contract test or a surviving mutant in contract-bound code | Seeded mutants must die: skip signature compare, drop dedup, off-by-one on cap, fast-forward to an untested commit, skip head check | `make contracts` |
| 4 Pre-apply | Plan diff as RDF; sealed rendered graphs | N and provider shapes on the after-state; diff shapes (no removed dead-letter, no widened grant, no pointer to an unchecked revision, no removed required check) | `forjar apply` refuses; no skip flag | A plan removing a dead-letter queue or a required check is refused | `forjar apply --dry-run` |
| 5 Post-apply | Observed graph from API read-back | Same N and provider shapes; C-09 | Apply fails, pointer not moved or moved back, andon raised for that resource and its dependents | Out-of-band change (wildcard policy, App removed from bypass list) detected on next read | `forjar drift --shapes` |
| 6 Canary | The deployed thing, before the pointer moves | Pipeline: C-02, C-03, C-06, C-07, C-08, C-13. Merge queue on a sandbox repo: C-14, C-16, C-17. Pool: C-10, C-11, C-12. | Promotion blocked, rollback taken | Broken candidates must not promote: signature check off; seeded failing PR at each batch position; canary 7 of 8 | `forjar canary --provider local` |
| 7 Runtime | OpenTelemetry spans from the collector, continuously | C-01, C-03, C-04, C-05, C-08, C-10, C-12, C-14, C-15, C-17, C-18 as span monitors | Violation writes the andon (kill-switch file) scoped to the violating resource and its dependents (section 15 item 4): their applies refuse, and if the resource is a merge queue that repo stops merging, until a human clears it | Replaying a recorded violating span set trips the andon | `forjar watch-contracts --from spans.jsonl` |

Coverage: C-01: 3, 7. C-02: 3, 6. C-03: 6, 7. C-04: 3, 7. C-05: 3, 7. C-06: 3, 6. C-07: 3, 6. C-08: 6, 7. C-09: 3, 5. C-10: 3, 6, 7. C-11: 3, 6. C-12: 3, 6, 7. C-13: 2, 6. C-14: 3, 6, 7. C-15: 3, 7. C-16: 3, 6. C-17: 3, 6, 7. C-18: 3, 7. C-19 to C-24: 3, 6 (bound in R-01 to R-06). C-25: 1, 3, 7 (bound in M03). A CI check fails if a contract has no stage binding or a stage has no falsifier fixture. Every stage has a local command against the `local` provider.

## 10. (f) PR plan

Each PR under 400 changed lines, files under 500 lines, 95% coverage, clippy clean, fake-backed tests, and its own pmat ticket (`Pmat-Ticket:` trailer; ticket filed before the branch). Live checks run in gated jobs against a sandbox and are never a PR's only test. **[N]** = carries the neutral layer.

### 10.1 Webhook pipeline on aws (ships first)

| PR | Change | Test |
|---|---|---|
| W01 [N] | Spec doc; neutral `ResourceType` variants; spec structs for `function`, `queue`, `workflow`, `service_identity`, `log_sink` | serde roundtrip; unknown key rejected |
| W02 [N] | `crates/forjar-neutral`: `Provider` trait, capabilities, expansion | expansion golden; unsupported capability fails by name |
| W03 | Seam (option A): `forjar provider check/apply/state-query`; dispatch rows; target guard | script snapshot; wrong account refused |
| W04 | `crates/forjar-aws`: `SqsApi`, `IamApi`, `LogsApi` and fakes; `log_group`, `sqs_queue` | second apply 0 writes |
| W05 | `iam_role` from neutral grants; canonical JSON | grant table; wildcard never produced |
| W06 | SDK adapters for SQS, IAM, Logs behind `aws-sdk` | request builders; gated live smoke |
| W07 | Toolchain pins (Zig, cargo-zigbuild) as forjar resources; deterministic zip; ELF checks; dual entry adapter library | same input same hash; wrong arch refused; x86_64 and arm64 both build |
| W08 | `LambdaApi`; `lambda_function`, `lambda_url` (publish, check, pointer last) | failure injection leaves pointer unchanged |
| W09 | Lambda SDK adapter; collector extension layer, pinned | request builders against the `LambdaApi` fake; gated live smoke |
| W10 [N] | RDF emitter (author, plan, rendered) | golden N-Triples; stable hash |
| W11 [N] | SHACL subset validator | pass and fail graph per component |
| W12a [N] | N01 to N06 | one bad fixture per shape |
| W12b [N] | N07 to N12 | one bad fixture per shape |
| W12c [N] | A01 to A03, A06; gates; Cargo metadata agreement check; `cargo lambda deploy` lint | one bad fixture per shape and per check |
| W13 [N] | Neutral workflow model and validation | unsupported step rejected |
| W14 | ASL renderer; `SfnApi`; version and alias apply; adapter | golden JSON; pointer-last |
| W15 [N] | `crates/forjar-local`: Runtime API emulator (cargo-lambda-watch as reference or embedded) and HTTP mode | hello binary both ways; timeout kills |
| W16 [N] | Local queue core | property tests |
| W17 | Local queue SQS-protocol front, journal | SDK client against local endpoint |
| W18 [N] | Local workflow runner, history, replay | divergence detected |
| W19 | Rollback command; post-apply observed graph re-check | pointer back; injected drift caught |
| W20 [N] | Tracing: ids, `traceparent`, `ureq` OTLP export, lab-host collector config forwarding to X-Ray | three spans, one id |
| W21 [N] | Event fixtures and `forjar local function invoke --fixture` | every fixture verifies with the test secret |
| W22a [N] | Contracts C-01 to C-05 and harnesses | `pv validate`; seeded mutants die |
| W22b [N] | Contracts C-06 to C-09, C-13 and harnesses | `pv validate`; seeded mutants die |
| W22c [N] | `make contracts`; mutants gate; stage-binding check | a contract unbound to a stage fails; a surviving mutant fails |
| W23 [N] | `forjar canary` contract run; `forjar watch-contracts`; andon file | broken candidate not promoted; violating spans trip andon |
| W24 [N] | `forjar new function` scaffold | fresh scaffold passes stages 1 to 3 |
| W25 | `examples/webhook-pipeline/`: receiver (trimmed envelope), consumer with refetch, neutral YAML, `make` targets | local end to end: handled once, bad signature 401, poison dead-lettered and replayed |
| W26 | Redelivery reconciler for failed deliveries | fake GitHub: missed delivery is re-requested once |
| W27 | Live rollout beside polling, compare, switch | shadow-compare logic against recorded event fixtures (fake); then the live shadow report and GitHub API calls per hour before and after (to be measured) |

### 10.2 Merge queue (right after the webhook pipeline)

| PR | Change | Test |
|---|---|---|
| M01 [N] | `merge_queue` type; N18 to N23; measure T and f per repo and record them | one bad fixture per shape |
| M02 | Model GitHub for tests (refs, PRs, checks, events) | model self-tests |
| M03 | `examples/merge-queue`: queue state fold from events; priority then FIFO; hotfix actor check (N22) | C-15, C-17 property tests; hotfix by a non-listed actor queues as normal; a PR without the prah receipt or `Pmat-Ticket:` trailer is refused entry (N23, C-25) |
| M03b | Journal rebuild from GitHub (labels, open PRs, refs) on the model | deleted or corrupt journal rebuilds to the same queue state |
| M04 | Batch commit builder and App-token git operations (against the M02 model and its fake token; the real App arrives in M08, before any live run) | tested SHA equals pushed SHA on the model |
| M05 | Train workflow in neutral form: form, test, green (on the M02 model and its fake token) | C-14; local replay |
| M06 | Bisect (parallel prefix and binary), eject, re-queue | C-16 for every culprit position, b in 1..=16 |
| M07 | Head-moved handling; flake retry; speculation | C-18 with injected events at every step |
| M08 | `merge` identity, branch protection read-back, drift | App missing from bypass list is drift |
| M09 | Runtime monitors and canary scenarios for C-14 to C-18 | seeded violation trips andon |
| M10 | Rollout: one sandbox repo, then one real repo, then eight; measure merges per hour and API calls | rollout gate logic on the model (stop on red C-14 or C-17); then measured throughput against section 8.2 |

### 10.3 Spot provisioning on aws (after M10)

| PR | Change | Test |
|---|---|---|
| S01 [N] | `image_registry`, `compute_pool` types; N13 to N17 | one bad fixture per shape |
| S02 | `ecr_repository` + `EcrApi` + adapter | lifecycle JSON golden |
| S03 | Registry authentication for push by digest | pushed digest equals built digest |
| S04 | `ec2_launch_template`; A04 | new version per change |
| S05 | `ec2_fleet` + `Ec2FleetApi`; caps; client token; A05 | cap breach refused before any call |
| S06 | `event_rule` | rule and target golden |
| S07 [N] | Contracts C-10 to C-12 | property tests on the local runner |
| S08 [N] | Lifecycle workflow in neutral form; runner-probe; callback completion from the consumer | happy path, 7 of 8 rolls back, interruption during canary |
| S09 | SDK adapter for the existing `Ec2Api` trait | existing lifecycle tests pass on both adapters |
| S10 | Shadow run beside the keeper, cutover, keeper removal | parity on recorded keeper decision logs (fake): every recorded decision reproduced; then the live shadow parity (to be measured) |

### 10.4 Kubernetes set (second provider; lab hardware first)

| PR | Change | Test |
|---|---|---|
| K01 | `crates/forjar-k8s`: manifest model, server-side apply and read-back, fake API server | second apply no-op; foreign field change is drift |
| K02 | Manifest to RDF; K01 to K06 | one bad manifest per shape |
| K03 | `service_identity`: ServiceAccount, Role, RoleBinding; IRSA and Workload Identity | grant table golden |
| K04 | `function`: Deployment, Service, NetworkPolicy, collector sidecar | rendered pod passes K shapes |
| K05 | `log_sink` and collector rendering | config golden |
| K06 | `queue` on JetStream; dead-letter republisher | republisher property tests on the local queue core; conformance suite (gated) |
| K07 | Workflow runner as a pod with durable journal | kill-and-resume replay |
| K08 | Runner controller: `workflow_job` event to ephemeral runner pod | one pod per job, deleted after |
| K09 | `compute_pool` for lab nodes and spot or preemptible node pools | caps and floor on fakes |
| K10 | Merge queue and lifecycle workflow on Kubernetes (same neutral files) | M and S replay scenarios |
| K11 | Lab bring-up on gx10, intel, lambda | bring-up plan and read-back on the fake API server; then canary stage green |
| K12 | EKS or GKE target | request builders on fakes; gated live smoke |

### 10.5 Google Cloud set (third)

| PR | Change | Test |
|---|---|---|
| G01 | `crates/forjar-gcp`: traits, fakes, target guard | fake semantics |
| G02 | `service_identity`; G01 shape | no primitive roles |
| G03 | `image_registry` on Artifact Registry | settings golden |
| G04 | `function` on Cloud Run | pointer-last |
| G05 | `queue` on Pub/Sub | adapter request builders on fakes; conformance suite (gated) |
| G06 | Workflows renderer including callbacks | C-13 scenarios |
| G07 | `log_sink`; collector export to Cloud Trace | one trace id |
| G08 | `compute_pool`: instance template, regional MIG, Spot; G02 shape | caps on fakes |
| G09 | Merge queue and lifecycle workflow on gcp | M and S scenarios |
| G10 | Live rollout | rollout gate logic on fakes; then canary stage green |

Client crates for Kubernetes and Google Cloud: choice and fit not measured.

### 10.6 Cost and risk of portability

| Item | Assessment |
|---|---|
| Extra work before aws ships | About 5 PRs are purely neutral overhead (W01, W02, W13 split from W14, the neutral halves of W10 to W12). The other [N] PRs were already required by decisions 2, 3 and 6. Elapsed-time cost: not measured. |
| Delay to the webhook pipeline | Main cost. W03 to W09 do not wait on the full neutral layer. |
| Wrong abstraction | One real cloud can still shape the neutral layer like aws. The `local` provider is a second implementation from W15, and capabilities reject instead of approximating. Expect a breaking revision when Kubernetes lands. |
| Lowest common denominator | Workflow and queue features are the intersection; provider strengths only through listed overrides. |
| Semantic gaps | Section 12, items 5 to 8. |
| Test surface | Three conformance suites, three sets of rendered shapes, gated live jobs per provider. |
| Operating our own controller, runner pod, JetStream and merge queue | New software to run and patch; the price of not adopting ARC, Argo or a hosted merge queue. |

## 11. (g) Toyota Way and cloud practice

| Principle | Mechanism |
|---|---|
| Jidoka | Seven-stage chain; any failure stops the line; pointer moves last; red batch stops and bisects; runtime violation is an andon blocking applies and merges of the violating resource and its dependents (15 item 4) |
| Poka-yoke | Intent-only YAML; grants not raw policy; typed tasks; pin file as only image source; target guard; no skip flag; YAML is the single source with the Cargo metadata check; merge only by App identity; scaffold with shapes and contracts pre-wired |
| Standard work | One neutral YAML, one plan, one apply, one local loop; one train and one lifecycle workflow on every provider; `make` targets as entry points |
| Genchi genbutsu | Drift and post-apply from API reads; production executions replay locally; T and f measured before tuning batches |
| Kaizen | Each incident becomes a shape or contract with a falsifier |
| Andon | Dead-letter depth, failed runs, rollback steps, span violations raise the kill switch for the violating resource and its dependents (15 item 4); "not measured" counts as failure |
| Heijunka (levelling) | Batching and speculation depth cap smooth CI load across 8 repos |

Practices applied: least privilege per function, workflow, pool and merge identity; no wildcards; secrets by name; dead-letter on every queue; long polling; ack timeout at six times handler time; ordered queues with content-independent dedup; immutable revisions with a release pointer; concurrency limits on public endpoints; explicit log retention; tracing on; encryption at rest; hardened metadata service; no public IPs; immutable tags and digest references; diversified interruptible capacity with a stable floor; interruption handled by event; idempotency tokens; non-root pods, limits, default-deny network policy; pinned toolchains and extension layers.

## 12. (h) Top risks

1. **Seam internals.** Option A is decided, but how the executor hashes and stores script output is unread. Read `execute_wave_parallel` and `tripwire/drift.rs` before W03.
2. **SDK cost.** MSRV, compile time, binary size, licence results for `aws-sdk-*`: not measured.
3. **GitHub does not automatically redeliver failed webhooks.** W26 adds a reconciler; until then a receiver outage loses events.
4. **Refetch load.** Trimmed envelopes move cost to refetches. Conditional requests and caching are needed or the API limit problem returns in a smaller form. Measure in W27 and M10.
5. **JetStream gaps.** No native dead-letter queue or per-key exclusive ordering; both need our code. To verify in K06.
6. **Pub/Sub gaps.** No caller-supplied dedup id (C-02 carries the guarantee); ack deadline upper bound must satisfy N05. To verify in G05.
7. **Workflow rendering.** Step Functions and Google Workflows differ on retries, errors, map and callbacks. If C-13 cannot hold for a feature, it leaves the neutral set.
8. **Local and provider drift.** Mitigation: shared conformance suites in gated live jobs.
9. **Merge queue state.** Event-sourced journal on one controller, with no neutral state store. A lost or corrupt journal must be rebuildable from GitHub (labels, open PRs, refs); that rebuild path is tested in M03b.
10. **Merge queue assumptions.** C-16 holds for deterministic checks; flaky tests cause false ejections and extra runs. Throughput in 8.2 rests on unmeasured T and f. Fast-forward of a merge commit changes how PRs show as merged and conflicts with squash-only policies (decided: 13 item 3).
11. **Merge authority.** The App can push to protected branches. Its key is the most valuable secret in the system: read grant to one identity, rotation, and C-14 at runtime as the detective control.
12. **SHACL subset and derived triples.** Trust moves into planner code the shapes cannot see. Per-component tests; derived facts covered by property tests.
13. **pv fit.** Schema targets numeric kernels with paper references. Whether behaviour contracts validate and what `pv tla` emits: not measured. Fallback: property tests with the pv YAML as index.
14. **Runtime monitors and andon blast radius.** Sampling or a collector outage hides or fakes violations; one false positive stops applies and merges of the violating resource and its dependents (15 item 4). Collector down counts as "not measured" and blocks only the merge queue's runtime check; a logged human clear is required.
15. **cargo-lambda reuse.** Whether `cargo-lambda-watch` is usable as a library and passes `cargo deny`: not measured. Fallback is our own emulator. Zig or zigbuild regressions are contained by pins.
16. **Collector as a Lambda extension.** Cold-start and memory cost not measured; the 5 s receiver timeout and GitHub's 10 s limit leave little room.
17. **Lab credentials and network.** Short-lived, queue-scoped credentials for the lab puller. Decided for W and M: lab-host identities (puller-id, merge-id, and the lab collector writing `tracing`) assume their roles by IAM Roles Anywhere with a lab-CA certificate and 1-hour sessions; no long-lived access key exists. Any lab-network listener for the K set (JetStream, Ingress) is decided at the go after M10, not in this rev. No public IP on pool units needs a NAT path or private endpoints; cost not measured.
18. **Keeper cutover.** Unlisted behaviour; shadow mode with decision-log comparison; no parity target yet.
19. **Unverified provider behaviour.** Function URL with weighted alias, short-workflow history via logs only, gcp preemption notice length, lab Kubernetes state.

## 13. Decisions on the former open questions (the operator 3 Dec 06:36 local, binding)

1. Agent work queues are ordered per pull request (repository plus PR number); the merge queue stays ordered per repository.
2. Our own runner controller on Kubernetes, not Actions Runner Controller.
3. Merge method: fast-forward the base branch to the tested merge commit (C-14 stays exact SHA equality).
4. Priorities: `hotfix` and `normal`; only arbiter-cop or the operator may set `hotfix`.
5. Measured 3 Dec 05:38Z: no Kubernetes on lambda, gx10 or intel (no kubectl, k3s, microk8s or kind; no kubelet units). The K set starts with a cluster bring-up PR. Lab registry today: the `localhost:5000` registry on spot boxes only; the lab registry for K is a decision inside K01.

Answered and removed: seam (option A), code location (`examples/`), large payloads (trimmed envelope plus refetch), collector (OpenTelemetry Collector on the lab host forwarding to X-Ray).

## 14. forjar versus Terraform: coverage and the cookbook (the operator 3 Dec 06:30 local, binding)

forjar competes long term with Terraform.

| Terraform keeps | forjar keeps | forjar adds |
|---|---|---|
| Provider plugins per cloud, partly generated (Google from Magic Modules YAML; AWS `awscc` from CloudFormation schemas; general knowledge, to verify) | Providers per cloud: aws, kubernetes, gcp | One provider-neutral layer: intent once, rendered per provider |
| Lock file pinning provider versions | Lock file with BLAKE3 hashes of provider and recipe versions | Contracts bound to each locked version |
| Registry of versioned modules | paiml/forjar-cookbook, versioned recipes (semver) | Each recipe ships its SHACL shapes, pv contracts, event fixtures and golden renders |
| Acceptance tests against real clouds | Scheduled canary per recipe per provider | The same canary against `forjar local`; failure is an andon on that recipe version |
| Policy bolted on (Sentinel, OPA) | — | SHACL and pv at all seven stages (section 9) |
| No runtime story | — | Local replay of functions, queues and workflows with tracing; our own merge queue |

Coverage: the long tail is GENERATED from cloud API definitions: AWS Smithy service models (the models the Rust AWS SDK is generated from) or CloudFormation resource schemas, Google discovery documents, Kubernetes OpenAPI and CRD schemas. Generated resources get read-back drift and a default shape set (encryption, no public exposure, tags, least privilege where expressible). Core resources (function, queue, workflow, compute_pool, merge_queue) stay hand-written with full contracts. Generator: `forjar gen provider --from <model> --service <name>` emits types, `spec_of`, plan diff, SDK calls and default shapes; output is committed, reviewed and tested like hand code. First generator PR, after the go that follows M10 (13 and 15): G-GEN-01, one AWS service (SQS) generated and compared field by field with the hand-written `sqs_queue`.

Cookbook upkeep (owner cookbook-cop, Opus with Haiku workers): today 100 recipes, none for any cloud, 1 PR merged in 30 days, pinned to forjar 1.32 (measured 3 Dec 05:35Z). On a timer: diff upstream API definitions against forjar and open PRs; canary every recipe; publish a compatibility table (recipe x provider x version, measured). Breaking change = new major version, a migration note and a SHACL shape that flags the old use; deprecation warns for 2 releases, then refuses.

`forjar import-terraform` (HCL and state to forjar YAML, SHACL findings as the migration report) ships after AWS, like `import-makefile`.

## 15. Gemini review (3 Dec 05:36Z): DEFECT, and the answers

| Gemini point | Answer |
|---|---|
| 1. Massive over-scope: multi-cloud Terraform competitor, own Lambda emulator and workflow engine in about 60 PRs | Accepted as a sequencing rule: only W (webhooks) and M (merge queue) are committed now. S, K, G and the generator (G-GEN) start only after M10 measures merges per hour. Each set is a separate go or no-go. |
| 2. Own merge queue: parallel prefix and speculation rest on unmeasured assumptions; race risk | M01 measures T and f per repo before any tuning. Races are covered by C-14 (merge only the tested SHA) and C-18 (head moved means re-test), and the base ref moves only by compare-and-swap on the parent. Port aprender MQ4 instead of writing a second algorithm. |
| 3. Over-engineered compliance chain (RDF, SHACL, span contracts) | Kept: SHACL and pv are the operator's ruling and forjar's differentiator over Terraform. Cost cut: a small SHACL-core subset, shapes added only when an incident or a contract needs one. |
| 4. Fragile andon: one span violation halts all applies and merges | Changed: the andon is scoped to the violating resource and its dependents, not the whole fleet. A collector outage blocks only the merge queue's runtime check (C-14 also holds at build and canary). A human clears with a logged reason. |
| 5. Own emulators duplicate vendor maintenance | Kept, bounded: only the subset the neutral layer allows, each with a conformance suite run against the real service in a gated job. Unsupported features are rejected, not approximated. |
| Cut: defer RDF/SHACL and contracts | Rejected (the operator ruling). Deferred instead: SHACL shapes for providers not yet shipping (K, G). |
| Cut: use GitHub merge queue | Rejected (the operator 06:07 local: no more GitHub dependence). |

## 16. forjar for harness engineering, loop engineering and the USF (the operator 3 Dec 06:34 local)

The same neutral layer and enforcement chain can declare the software factory itself. Proposed follow-on spec FJ-USF-001, after W and M.

| USF concept | Today (measured 2-3 Dec) | forjar resource | Enforced by |
|---|---|---|---|
| Harness: an agent session (cop) with model, account, lane prompt, socket, worker cap | rows in `fleet/cop/cops.tsv`, tmux sockets, LANE.md files, relaunch scripts | `agent` (neutral; providers: tmux on lab hosts now, pod on Kubernetes later) | SHACL: model from an allowed set, account declared, lane file present, working dir on RAID. Drift: running session model and socket read back against the roster (caught 3 Dec: aprender-cop on Haiku against Sonnet in the roster; two cops in the default socket) |
| Loop: sense, decide, act on a timer (LOOP-001) | systemd timers on lambda (fleet-sense, cop-restart, pane-scan) and a cloud hourly trigger | `loop` = a `workflow` with a schedule trigger and a single owner | pv: one restarter per agent; every active agent emits output within N minutes; a P0 owner idle 3 minutes is nudged |
| Live edits must reach a PR within 60 minutes; canary before runner changes (USF U18, U19, infra PR 5860) | rules in text; the keeper checkout froze for 12 hours on uncommitted edits | `checkout` with a declared clean state | Drift shape: a dirty checkout older than 60 minutes is an andon |
| Merge flow (arm-watch, merge train) | shell plus GitHub auto-merge | `merge_queue` (section 8) | C-14 to C-18 |
| API budgets per role | 3 GitHub Apps, profiles in mint scripts | `service_identity` with a declared budget | pv: keeper never paused by budget; SHACL: one role per App |
| Spot capacity | shell keeper, override file | `compute_pool` (section 8.3) | C-10 to C-12 |

One YAML then describes the factory: agents, loops, queues, merge queue, pools. forjar plans it, checks it with the same seven stages, and replays it locally.

### 13.1 Further decisions (the operator 3 Dec 06:39 local, binding)

6. Merge identity: a NEW dedicated GitHub App with merge-only permissions, on the branch-protection bypass list of the 8 key repos; its key readable by the `merge` identity only, rotated; C-14 checked at runtime. Created in M08 (needs the operator's GitHub sudo approval on his phone).
7. Live tests run in the CURRENT AWS account, isolated by tags (`forjar:stack`, `forjar:env=sandbox`) and resource-name prefixes; spot caps and quota are shared, so sandbox applies are refused when they would breach the spot cap (C-10).
8. Secrets in AWS SSM Parameter Store (SecureString); forjar references parameter names only; each function's identity gets read on its own parameters only.
9. FJ-USF-001 (agents, loops, checkouts, API budgets as forjar resources) is designed now in parallel; its build waits until W and M ship.

## 17. Render farm on the neutral layer (the operator 3 Dec 06:41 local)

Timing (binding): the render farm keeps its phase 1 queue (directories on the lab RAID moved by atomic rename) through the edX deadline of 5 Dec. It moves onto the neutral layer after the merge queue ships, as the first consumer outside CI, behind its existing Rust trait (claim, heartbeat, complete, fail), so workers do not change.

| RENDER-FARM-001 primitive | Neutral resource | aws | lab |
|---|---|---|---|
| Queue of chunks, leased, heartbeat | `queue` (lease = ack timeout; heartbeat = lease extension; failed chunk to dead-letter after N attempts) | SQS FIFO (chunk key as dedup id; A03) | our local queue on the RAID |
| Workers pulling by capability (`cpu`, `gpu`), GPU slots first | `compute_pool` with capabilities; spot units run the render worker beside CI seats (USF v1.6) | EC2 Fleet | fixed lab hosts (lambda RTX 4090, gx10 GB10, intel) |
| rmedia binary in the image; binary sha in the chunk key | `image_registry` by digest from the pin file | ECR | lab registry (K01 decision) |
| Assemble after all chunks | `workflow` (map over chunks, wait, join) | Step Functions | our runner |
| Store, content-addressed by chunk key | out of scope here (stays RAID; S3 for spot output per USF v1.8) | — | — |

Shapes (RF01 to RF12 of USF 7e become SHACL on the same plan; new ones):

| Id | Rejects |
|---|---|
| R01 | A render job whose chunk key does not include the binary sha, font digests and drawing backend |
| R02 | A render queue whose ack timeout is under 3 x the measured p99 chunk render time |
| R03 | A render pool without a `gpu` capability ordering rule (GPU slots first) on hosts that have a GPU |
| R04 | A pool offering more cpu slots than cores minus 4 (USF v1.7 cap) |

Contracts:

| Id | Proves |
|---|---|
| C-19 chunk never overwritten | Publish is no-overwrite; an existing key is never replaced (USF W5a) |
| C-20 lease covers render | No chunk is rendered by two workers at once; a worker whose lease was taken stops and removes its staging file |
| C-21 skip by key | A chunk whose key, frame count and digest are in the store is not rendered again |
| C-22 GPU tolerance gate | A GPU chunk is published only when sampled frames are within the signed per-pixel tolerance of the CPU reference |
| C-23 GPU first, never fail without GPU | A worker with a passing GPU fills GPU slots first; a missing or failing GPU is a warning, never a failure |
| C-24 assemble once | Assembly runs once per job, after every chunk is complete, with no re-encode |

PRs: R-01 to R-06 after M10 and after 5 Dec: neutral render job type and shapes; queue adapter behind the existing trait; worker capability probe binding; assemble workflow; contracts C-19 to C-24 with property tests; shadow run against the RAID queue, then cutover.

## 18. paiml-implement (prah, RAH-001) and the merge queue (the operator 3 Dec 06:43 local)

prah is the agent harness, a separate private repo that forjar provisions on fleet hosts pinned to a tag; it is not merged into forjar. Measured 3 Dec: forjar has no prah dependency in `Cargo.toml`; forjar holds 189 `.quorum/` receipts written through prah's quorum-review skill; forjar's release gate E requires an unwaived receipt for every merged PR.

Consequences for this spec:

| Item | Rule |
|---|---|
| Merge queue entry | A PR enters only with a valid prah three-lane quorum receipt (`.quorum/<branch>.json`: at least 3 lanes, no lane on the author's model, no waiver, valid only for the PR head the train tests: the receipt records the reviewed SHA, and it is valid when the head equals that SHA or the only commits after it add the receipt file itself; any other later push voids it) and a `Pmat-Ticket:` trailer. New shape N23 (N22 is the hotfix-actor shape). |
| Contract | C-25: no PR is merged without the receipt and trailer that gate E later checks; the merge queue and the release gate read the same predicate. |
| Who merges | The merge App (decision 6), never a prah worker; prah orchestrators keep re-running gates but do not push to main. |
| FJ-USF-001 | The `agent` resource's harness is prah: version pin, hooks, slot cap, quorum lane models and routing are declared and drift-checked (prah `verify.sh` as read-back). |
