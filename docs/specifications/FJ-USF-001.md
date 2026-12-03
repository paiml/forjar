# FJ-USF-001 (plan, rev 2): the Unified Software Factory as forjar resources

Status: design plan, revision 2, 3 Dec 2026. Supersedes rev 0 and rev 1 in full. Nothing was built or run.

What changed from rev 1: prah (prah) is retired, not kept. Its generic engine moves into public forjar as crate `forjar-agent`; its fleet policy, two skills and the RAH-001 spec move to private infra; its shell is deleted. Four more neutral types (`quorum`, `agent_pool`, `token_budget`, `model_server`), local models, token telemetry, and the arbiter daemon as the single scheduler. Shapes hold at 15 and contracts at 12 by consolidation. The fate table, PR plan and risks are rewritten.

Evidence tags:

| Tag | Meaning |
|---|---|
| [R] | Read in this session: the checkout at the forjar checkout (branch `docs/fj-serverless-001`, head `f7e2034`), or the remote copy of FJ-SERVERLESS-001 on that branch (sections 17 and 18 present) |
| [B] | From the brief or the coordinator's follow-ups (measured 29 Nov to 3 Dec by others); not re-measured here |
| [Mem] | From the owner's stored supervisor rulings |
| [G] | My guess or proposal; needs a ruling or a measurement |
| not measured | Nobody has read it |

Not read: no Projects tool here, so the unified spec, LOOP-001, the v1.22 delta, SELF-WORK-001, FLEET-ARCH-001, the course synopsis, the three prah project docs and the rulings file are **not measured**. The prah repo, the arbiter repo, aprender (`apr`) and every script on the lab host were not read: statements about them are [B]. USF rule numbers other than U18 and U19 are not cited. OpenTelemetry GenAI attribute names, tmux, Claude Code and GitHub API behaviour are from general knowledge and marked "to verify". `pmat query` is not installed in this workspace; code search was by direct reads.

---

## 0. Binding decisions and repo facts

### 0.1 Binding decisions (the owner, 3 Dec 2026, Madrid time) [B]

| # | Time | Decision |
|---|---|---|
| 1 | 06:34, 06:39 | FJ-USF-001 is designed now. Rev 0 and rev 1 read this as "build waits for W and M". Decision 4 below starts part of it now; see Q1. |
| 2 | 06:45 | Option B: forjar declares and checks the harness, and forjar's workflow runner runs the supervision loops, replacing `fleet-sense.sh`, `cop-restart.sh`, `pane-scan.sh`, `never-stop.sh`. Cutover by shadow run: both decide, only old acts, decisions compared, then timers removed. |
| 3 | 06:43 | Merge queue entry requires the three-lane quorum receipt and a `Pmat-Ticket:` trailer (FJ-SERVERLESS-001 section 18, C-25). |
| 4 | 06:48 | **Retire prah.** Generic engine (prah-core, prah-lint, generic parts of prah-exec: slot lock, model gate, quorum receipt check, receipt lint) moves into public forjar as crate `forjar-agent` and the `agent`/`harness` provider, meeting forjar's gates. Fleet policy (routing values, quota weights, `models.tsv`, repo and lane lists, hook config), skills `prah` and `quorum-review`, and the RAH-001 spec move to private infra. pv contracts sit beside the code they bind. `install.sh`, `verify.sh`, loop and glue shell are deleted once forjar replaces them. Start now in parallel: policy files to infra first; engine into forjar once the agent resource exists; prah frozen except fixes; no secrets in forjar. Supersedes "prah stays a separate repo" and "prah stays the in-session hook runtime". |
| 5 | 06:50 | Local models do the third quorum lane and quota fallback (admitted only via `lanes local admit` plus parity), cheap work (summaries, triage, log digests), and coding workers via `apr code` on small tickets. |
| 6 | 06:50 | Telemetry: OTel spans per agent turn with GenAI semantic conventions (tokens in, out, cached, model, cost, account) through the lab collector into SQLite on the lab RAID beside the render DB, with a dashboard for the owner. X-Ray only for AWS traces. |
| 7 | 06:50 | The arbiter daemon (code) is the single scheduler, from per-PR queues and declared budgets. controller-agent audits and handles exceptions. |
| 8 | 06:50 | New resources `quorum`, `agent_pool`, `token_budget`, `model_server`. New contracts: quorum independence; routing never exceeds a budget; local lane only after admission; each work item assigned once; token accounting conserves within tolerance. |

### 0.2 Measured facts [B]

| Topic | Fact |
|---|---|
| Fleet | About 26 cops, Claude Code sessions in tmux on one lab host; rows in `fleet/cop/cops.tsv`; `handoff/<cop>/LANE.md`; four shell timers; `LOOP-STATE.json` every 5 min; orders appended to `handoff/controller-agent/ORDERS.md` and typed into the pane |
| prah | v1.8.5; crates prah-core, prah-exec, prah-lanes, prah-lint, prah-cli; hooks `subagent-lock.sh` (SessionStart, SubagentStart, SubagentStop), `gh-comply-guard.sh` (Bash), `compact-pressure.sh`; slot cap; one orchestrator per repo path per host; three-lane quorum receipt; routing R-1 to R-7; `install.sh`; `verify.sh` prints `verify: N/N OK`. main `<commit>` (29 Nov): tests 2,186 files, docs 405, crates 153 files (108 `.rs`), skills 83, contracts 26, scripts 23, hooks 4, 303 shell files |
| apr 0.75.4 (05:52Z) | Verbs run, serve, chat, code (local coding assistant via realizar), mcp, gpu (VRAM reservation), bench (at least 10 tok/s), parity, eval, qa, distill, finetune. `apr serve run <gguf> --port 8081` runs now with Qwen3-0.6B-Q4_K_M. OpenAI-compatible API on `apr serve`: not measured |
| prah local lanes | `prah lanes local probe|admit|review` with a parity receipt |

### 0.3 forjar repo facts [R]

| Fact | Where | Consequence |
|---|---|---|
| Workspace licence is `MIT OR Apache-2.0`; version 1.34.3; MSRV 1.89; members `crates/*` and `.` | `Cargo.toml` | The ruling says Apache-2.0. A crate under `crates/` inherits the dual licence unless it sets its own. Q2. |
| `crates/` holds `forjar-contracts` and `forjar-contracts-macros`, each with a `VENDORED.md` | `crates/` | Precedent for code brought in from another repo with a provenance file. `forjar-agent` follows it. |
| `ResourceType::AmiBake` is declared with no codegen row ("declaration only in slice 1") | `resource_enums.rs`, `dispatch.rs` lines 54, 88, 205 | Precedent for landing the new types declaration-only now, before the neutral layer exists. It also fails with the recipe error message, which the new types must not copy. |
| `src/core/types/resource.rs` is exactly 500 lines | `wc -l`; CLAUDE.md gate | The first PR that adds a flattened spec field must split it. |
| New types are flattened spec structs with prefixed keys, each field `skip_serializing_if` | `ec2_spot_seat_types.rs` | Eleven types follow it. |
| Trait-plus-fake; "a failed read is `Err`, never none" | `src/resources/ec2_spot_seat/api.rs` | Every adapter here copies it. |
| Drift has digest mode and assertion mode; unanswered query is `UNMEASURED` and fails `--tripwire` | `tripwire/drift/task_check.rs`, `unmeasured.rs` | Config uses digests; health uses assertions; unreadable means blocked. |
| Kill-switch file refuses apply | `resources/cloud_instance/mod.rs` | Scoped andon. |
| Two receipt forms: 189 `.quorum/<branch>.json` (the one opened lists lanes as prose, no model per lane); a store form `{repo, pr, sha, author_model, verdicts:[{lane, model, verdict, blockers}]}` checked by `scripts/quorum-store-gate.sh` (767-line sibling `quorum-gate.sh`), needing at least 3 lanes over at least 3 distinct allowlisted models | `.quorum/`, `scripts/` | The receipt check being ported from prah meets a second implementation already in forjar. One Rust predicate replaces both (section 7). |
| `scripts/quorum-models.json` has 8 model ids and none for Fable 5.2 | file | Hand-kept allowlist; becomes rendered from the `quorum` resource. |
| `N22` is used twice in the remote FJ-SERVERLESS-001: hotfix actors (3.3) and the receipt entry rule (18) | remote spec | Renumber one. Q3. |
| `model` resource exists and calls `apr pull` when `apr` is on the path | `src/resources/model.rs` | `model_server` references a `model` resource for the weights. |
| `rusqlite` is optional under feature `db`; tracing is `TraceSpan` JSONL with FNV ids | `Cargo.toml`, FJ-SERVERLESS-001 0.2 | Token ledger ingest can use `db`. GenAI spans need the W20 tracing work. |
| `PMAT-838` (forjar watchdog) cancelled 11 Nov, "belongs in example/infra" | `docs/roadmaps/roadmap.yaml` | Reversed by decisions 2 and 4. Record it in the spec. |
| `examples/agent-deployment.yaml`, `multi-agent-fleet.yaml`, `src/cli/agent_registry.rs` use "agent" for model-serving recipes | those files | Name collision; docs must separate the two. |
| forjar `scripts/` holds two Python files (`bench_update.py`, `quorum_evidence.py`) | `scripts/` | Outside this plan; noted against the no-Python rule. |

---

## 1. Architecture

### 1.1 End state: two repos

| Repo | Holds | Must never hold |
|---|---|---|
| paiml/forjar (public) | Crate `forjar-agent`: slot lock, model gate, quorum receipt check, receipt and trailer lint, hook entry points, harness verify, routing and budget engine, local-lane admission check. Eleven neutral types; tmux, apr and local providers; adapters and fakes; shapes; contracts beside the code; the workflow runner; replay tooling; one example with invented names | Secrets, account names, host names, repo and lane lists, routing values, quota weights, skills text |
| example/infra (private) | Fleet policy: routing values, quota weights, `models.tsv`, repo and lane lists, hook config. Skills `prah` and `quorum-review`. RAH-001 spec. Per-host forjar YAML. Generated roster. Shadow reports. Policy contracts | Engine code |
| the prah repo (private) | Frozen except fixes; archived read-only after the last host leaves it | New features |

### 1.2 Who does what

| Concern | In the session | Outside the session |
|---|---|---|
| Hooks (slot lock, `gh` guard, compaction pressure) | `forjar agent hook <event>`, registered in each account's Claude Code settings from infra hook config. Replaces the hook shell. | forjar drift: registrations and binary version |
| Model gate | `forjar-agent` reads the session model and refuses a ticket class the policy does not allow on it | forjar drift: effective model against declaration |
| Quorum | Skill `quorum-review` (infra) runs the lanes; `forjar-agent` checks and lints the receipt | Merge queue entry and release gate E call the same predicate |
| Routing | `forjar-agent` engine with infra policy values | arbiter daemon consumes the same policy and budgets when it assigns |
| Scheduling: which work item goes to which agent or pool, on which model | Nothing | **arbiter daemon, the only assigner.** forjar declares pools, queues and budgets, renders them as a fact file arbiter reads, and monitors arbiter's assignment journal against the contracts |
| Supervision: session exists, right socket, model, account, harness version; not dead | Nothing | forjar loops `sense` and `supervise` on forjar's runner |
| Idle cop with work available | Nothing | `sense` reports it as a fact; arbiter assigns. forjar restarts only dead or misconfigured sessions. [G] boundary, Q4 |
| Exceptions and audit | Nothing | controller-agent |
| Token and cost telemetry | Each turn emits a GenAI span | Lab collector, SQLite on the RAID, dashboard |

### 1.3 Providers

| Provider | Role |
|---|---|
| `tmux` | Now. Sessions, timers, files, checkouts on lab hosts. |
| `apr` | Now. `model_server` on lab hosts via `apr serve`; `apr code` workers in an `agent_pool`. |
| `local` | Fakes and a virtual clock for tests, canary and replay. |
| `kubernetes` | Later. No cluster exists on any lab host (FJ-SERVERLESS-001 13 item 5). |

forjar runs for a host's factory stack on that host, `machine: localhost`, target guard on hostname and machine-id.

---

## 2. (a) Neutral resources with YAML

Eleven types. The seven from rev 1 (`harness`, `agent`, `roster`, `loop`, `checkout`, `order_channel`, `api_budget`) plus `quorum`, `agent_pool`, `token_budget`, `model_server`. File in infra: `fleet/hosts/host-a.yaml` [G path]. `# [G]` marks placeholders; model ids, RAID path, account directories, App names, policy file names other than `models.tsv`, hook event names beyond the brief, budgets and weights are not measured.

```yaml
version: "1.0"
name: usf-host-a

params:
  raid_roots: [/data]                          # [G]
  socket_dir: /tmp/tmux-<uid>                       # [G]
  policy_dir: fleet/policy                         # infra; [G] path

resources:
  # ---------- harness: the forjar-agent engine plus fleet policy ----------
  harness:
    type: harness
    provider: tmux
    machine: localhost
    harness_engine: forjar-agent                   # prah | forjar-agent; prah only during migration
    harness_version: "1.36.0"                      # [G] forjar release that carries forjar-agent; exact pin
    harness_verify_checks: 0                       # N for "verify: N/N OK"; set from measurement
    harness_accounts: [<account>]                      # [Mem] <account-config-dir>
    harness_hooks_config: fleet/policy/hooks.yaml  # [G] name; hook config lives in infra [B]
    harness_hooks:
      - {entry: slot-lock,        events: [SessionStart, SubagentStart, SubagentStop]}   # was subagent-lock.sh [B]
      - {entry: gh-guard,         tool: Bash}                                            # was gh-comply-guard.sh [B]
      - {entry: compact-pressure}                                                        # event not measured
      # a fourth prah hook exists [B: 4 files]; name not measured
    harness_hook_failure: closed                   # [G] closed | open; see Q8
    harness_slot_cap: 8                            # [G] value and scope not measured
    harness_orchestrator_scope: repo_path_per_host # [B]
    harness_trailer: Pmat-Ticket                   # [B]
    harness_models: fleet/policy/models.tsv        # [B] file exists in prah today; columns not measured
    harness_routing: fleet/policy/routing.yaml     # [G] name; R-1 to R-7 values
    harness_quota_weights: fleet/policy/quota.yaml # [G] name
    harness_lanes: fleet/policy/lanes.yaml         # [G] name; repo and lane lists
    harness_quorum: review                         # the quorum resource
    harness_telemetry: {spans: gen_ai, collector: lab-collector, store: token-ledger}

  # ---------- quorum ----------
  review:
    type: quorum
    provider: tmux
    machine: localhost
    quorum_name: pr-review
    quorum_lanes_min: 3                            # [B]
    quorum_lanes:
      - {lane: A, model: haiku,  via: agents}      # [Mem] cheap mixed lanes; ids not measured
      - {lane: B, model: sonnet, via: agents}
      - {lane: C, model: qwen3-0.6b-q4_k_m, via: local-qwen, local: true}   # third lane local [B]; this model as a reviewer is [G]
    quorum_exclude_author_model: true              # [B]
    quorum_distinct_models: true
    quorum_local_requires: [admit, parity]         # [B] lanes local admit plus parity receipt
    quorum_waiver: false
    quorum_receipt: {path: ".quorum/<branch>.json", form: store, bind: [repo, pr, head_sha]}   # form: Q5
    quorum_trailer: Pmat-Ticket
    quorum_render_allowlist_to: scripts/quorum-models.json    # [R] what gate E reads in forjar today
    quorum_fallback_when_lane_out_of_quota: local-qwen        # quota fallback [B]

  # ---------- model_server (local models) ----------
  qwen-weights:
    type: model                                    # existing forjar type [R]
    machine: localhost
    name: Qwen3-0.6B-Q4_K_M
    path: /data/models/qwen3-0.6b-q4_k_m.gguf  # [G]
    checksum: "<blake3>"                           # required by shape U14

  local-qwen:
    type: model_server
    provider: apr
    machine: localhost
    server_name: local-qwen
    server_model: qwen-weights
    server_command: apr serve run                  # [B] "apr serve run <gguf> --port 8081" runs today
    server_bind: 127.0.0.1                         # [G] bind flag not measured
    server_port: 8081                              # [B]
    server_api: unknown                            # openai_compat | apr_native | unknown; not measured [B]
    server_vram_mb: 2048                           # [G] reserved through apr gpu [B]
    server_bench_min_tok_s: 10                     # [B] apr bench floor
    server_roles: [quorum_lane, quota_fallback, cheap_work]   # [B]; code_worker goes through apr code in a pool
    server_admission: {probe: required, admit: required, parity: required, receipt: state/usf/lanes/local-qwen.parity.json}   # receipt path [G]
    server_budget: tok-local
    depends_on: [qwen-weights]

  # ---------- token_budget ----------
  tok-<account>:
    type: token_budget
    provider: tmux
    machine: localhost
    tbudget_name: <account>
    tbudget_scope: account                         # account | pool | agent | model_server
    tbudget_account: <account>
    tbudget_window_s: 18000                        # [G] the account's real window and limit are not measured
    tbudget_limit_tokens: 0                        # not measured; must be set before stage 1 passes
    tbudget_floor_tokens: 0                        # [G] reserve held for P0 and the controller
    tbudget_cost_cap_usd: 0                        # [G]
    tbudget_shares: {controller-agent: 0.15, repo-agents: 0.45, pr-workers: 0.40}   # [G]
    tbudget_on_floor: route_to_local               # throttle | route_to_local | andon
    tbudget_fallback: local-qwen
    tbudget_tolerance: 0.02                        # [G] conservation tolerance

  tok-local:
    type: token_budget
    provider: apr
    machine: localhost
    tbudget_name: local
    tbudget_scope: model_server
    tbudget_window_s: 3600
    tbudget_limit_tokens: 0                        # [G] capacity from apr bench x window
    tbudget_floor_tokens: 0
    tbudget_on_floor: throttle
    tbudget_tolerance: 0.02

  # ---------- agent ----------
  repo-agent-a:
    type: agent
    provider: tmux
    machine: localhost
    agent_name: repo-agent-a
    agent_role: repo                               # controller | repo | operator
    agent_harness: harness
    agent_model: sonnet                            # [Mem]
    agent_account: <account>
    agent_account_dir: <account-config-dir>    # [G]
    agent_lane: handoff/repo-agent-a/LANE.md       # [B]
    agent_workspace: /data/cops/repo-agent-a   # [G]
    agent_socket: repo-agent-a                     # tmux -L <name>; never "default"
    agent_repo: example/repo-a
    agent_repo_path: /data/cops/repo-agent-a/aprender   # [G]
    agent_ticket_source: github:example/repo-a     # column exists [B]; format not measured
    agent_priority: p0
    agent_state: active                            # active | parked | retired
    agent_output_within_s: 1800                    # [G]
    agent_idle_report_s: 180                       # [Mem] P0 3 min, others 5 min; reported to arbiter
    agent_token_budget: tok-<account>
    agent_api_budget: gh-agents
    agent_restarter: supervise
    tags: [fleet, cop]

  controller-agent:
    type: agent
    provider: tmux
    machine: localhost
    agent_name: controller-agent
    agent_role: controller
    agent_harness: harness
    agent_model: opus                              # [Mem] authorised 2 Dec 22:22
    agent_account: <account>
    agent_account_dir: <account-config-dir>    # [G]
    agent_lane: handoff/controller-agent/LANE.md
    agent_workspace: /data/cops/controller-agent    # [G]
    agent_socket: controller-agent
    agent_repo: example/infra                        # [G]
    agent_repo_path: /data/cops/controller-agent/infra       # [G]
    agent_priority: p0
    agent_state: active
    agent_output_within_s: 900                     # [G]
    agent_idle_report_s: 180
    agent_inbox: orders-arbiter
    agent_token_budget: tok-<account>
    agent_api_budget: gh-agents
    agent_restarter: supervise
    tags: [fleet, cop]

  # ---------- agent_pool (multi-agent scheduling) ----------
  pr-workers:
    type: agent_pool
    provider: tmux
    machine: localhost
    pool_name: pr-workers
    pool_kind: headless                            # [Mem] one short-lived headless worker per PR
    pool_harness: harness
    pool_model: haiku                              # [Mem]
    pool_account: <account>
    pool_min: 0
    pool_max: 16                                   # [G] must fit harness_slot_cap scope
    pool_work_queue: agents                        # ordered per repository plus PR number (FJ-SERVERLESS-001 13 item 1)
    pool_scheduler: arbiter                        # exactly one; the arbiter daemon [B]
    pool_assignment_journal: state/usf/assignments.jsonl   # [G] written by arbiter, read by forjar
    pool_one_item_per_worker: true                 # one ticket per session [B]
    pool_lease_s: 3600                             # [G]
    pool_token_budget: tok-<account>
    pool_api_budget: gh-agents
    pool_workspace_root: /data/workers         # [G]
    pool_classes: [small, review, rebase]          # [G] values come from routing policy

  local-coders:
    type: agent_pool
    provider: apr
    machine: localhost
    pool_name: local-coders
    pool_kind: apr_code                            # [B] apr code via realizar
    pool_model_server: local-qwen                  # [G] whether apr code uses the served model or loads its own: not measured
    pool_min: 0
    pool_max: 2                                    # [G]
    pool_work_queue: agents
    pool_scheduler: arbiter
    pool_assignment_journal: state/usf/assignments.jsonl
    pool_one_item_per_worker: true
    pool_lease_s: 3600
    pool_token_budget: tok-local
    pool_workspace_root: /data/workers
    pool_classes: [small]                          # [B] small tickets only

  # ---------- roster (generated; replaces fleet/cop/cops.tsv) ----------
  cops-roster:
    type: roster
    provider: tmux
    machine: localhost
    roster_name: cops
    roster_select: {tag: cop}
    roster_path: fleet/cop/cops.tsv
    roster_format: tsv
    roster_columns: [name, socket, working_dir, account_config_dir, model, repo, ticket_source, state, pane]   # [B]
    roster_header: "# GENERATED by forjar from fleet/hosts/host-a.yaml; do not edit"
    roster_consumers: [sense, supervise, arbiter]

  # ---------- loops (forjar's workflow runner) ----------
  sense:                                           # replaces fleet-sense.sh and pane-scan.sh
    type: loop
    provider: tmux
    machine: localhost
    loop_name: fleet-sense
    loop_owner: fleet-rules                        # exactly one owner
    loop_schedule: {every_s: 300}                  # [B]
    loop_mode: shadow                              # shadow | act
    loop_inputs:
      - {from: cops-roster, kind: roster}
      - {from: sessions, kind: observed}
      - {from: harness, kind: observed}
      - {from: local-qwen, kind: observed}
      - {from: token-ledger, kind: observed}
    loop_outputs:
      - {to: handoff/supervisor/LOOP-STATE.json, kind: spool_fact}   # path [G]; arbiter ingests it [Mem]
      - {to: state/usf/loop-state.jsonl, kind: journal}
    loop_start_at: observe
    loop_steps:
      observe: {task: agent_observe,   over: roster, catch: [{errors: [all], next: andon}], next: verify}
      verify:  {task: harness_verify,  catch: [{errors: [all], next: andon}], next: servers}
      servers: {task: server_observe,  catch: [{errors: [all], next: andon}], next: budgets}
      budgets: {task: budget_observe,  catch: [{errors: [all], next: andon}], next: write}
      write:   {task: fact_write, end: true}
      andon:   {task: andon_raise, scope: sense, end: true}

  supervise:                                       # replaces never-stop.sh and cop-restart.sh
    type: loop
    provider: tmux
    machine: localhost
    loop_name: supervisorervise
    loop_owner: fleet-rules
    loop_schedule: {every_s: 300}
    loop_mode: shadow
    loop_inputs:
      - {from: sense, kind: loop_state, max_age_s: 600}
      - {from: cops-roster, kind: roster}
    loop_limits: {max_restarts_per_tick: 3, restart_cooldown_s: 600, max_restarts_per_agent_per_day: 2}   # [G]
    loop_start_at: decide
    loop_steps:
      decide:
        choice:
          - {when: {path: $.agent.session, in: [missing]},              next: spawn}
          - {when: {path: $.agent.socket_ok, in: [false]},              next: relocate}
          - {when: {path: $.agent.model_ok, in: [false]},               next: restart}
          - {when: {path: $.agent.harness_ok, in: [false]},             next: restart}
          - {when: {path: $.agent.idle_class, in: [dead, idle_over_restart]}, next: restart}
        default: hold                              # idle with work available is arbiter's to assign, not a restart
      spawn:    {task: agent_spawn,   retry: [{errors: [task_failed], interval_s: 5, max_attempts: 2, backoff: 2.0}], catch: [{errors: [all], next: andon}], end: true}
      relocate: {task: agent_restart, reason: wrong_socket, catch: [{errors: [all], next: andon}], end: true}
      restart:  {task: agent_restart, retry: [{errors: [task_failed], interval_s: 5, max_attempts: 2, backoff: 2.0}], catch: [{errors: [all], next: andon}], end: true}
      andon:    {task: andon_raise, scope: $.agent.id, end: true}
      hold:     {succeed: true}

  keeper-ff:
    type: loop
    provider: tmux
    machine: localhost
    loop_name: keeper-fast-forward
    loop_owner: fleet-rules
    loop_schedule: {every_s: 300}                  # [G]
    loop_mode: shadow
    loop_inputs: [{from: keeper-checkout, kind: observed}]
    loop_start_at: go
    loop_steps:
      go:    {task: checkout_ff, checkout: keeper-checkout, catch: [{errors: [dirty, diverged], next: andon}], end: true}
      andon: {task: andon_raise, scope: keeper-checkout, end: true}

  # ---------- checkout ----------
  keeper-checkout:
    type: checkout
    provider: tmux
    machine: localhost
    checkout_repo: example/infra                     # [G]
    checkout_path: /data/live/infra            # [G]
    checkout_ref: origin/main
    checkout_clean: true
    checkout_dirty_max_s: 3600                     # U18 [B]
    checkout_ff: {policy: ff_only, on_dirty: refuse_and_andon, on_diverged: refuse_and_andon}
    checkout_writers: [keeper-ff]
    checkout_consumers: [runner-keeper]
    checkout_live_edit: {capture: branch_and_pr, pr_within_s: 3600, review: fast_track_single}   # [Mem]
    checkout_canary_paths: [runner/**, images/**, startup/**]     # [G] U19
    checkout_deploy_guard: refuse_if_target_differs_from_last_deploy

  # ---------- order_channel ----------
  orders-arbiter:
    type: order_channel
    provider: tmux
    machine: localhost
    orders_name: controller-agent
    orders_path: handoff/controller-agent/ORDERS.md     # [B]
    orders_journal: state/usf/orders/controller-agent.jsonl
    orders_to: controller-agent
    orders_writers: [supervisor, arbiter]
    orders_append_only: true
    orders_id: monotonic
    orders_delivery: [file, pane]                  # [B]
    orders_ack: {by: controller-agent, path: handoff/controller-agent/ACKS.jsonl, timeout_s: 900}   # [G]
    orders_on_unacked: {redeliver_max: 2, then: andon}

  # ---------- api_budget (GitHub Apps) ----------
  gh-keeper:
    type: api_budget
    provider: tmux
    machine: localhost
    budget_app: example-keeper                 # [G] App names not measured
    budget_role: keeper                            # exactly one role per App
    budget_limit_per_hour: 12500                   # [B]
    budget_per_hour: 12500
    budget_floor: 2500                             # [G]
    budget_consumers: [runner-keeper, keeper-ff]
    budget_on_floor: andon
    budget_identity: keeper-id

  gh-agents:
    type: api_budget
    provider: tmux
    machine: localhost
    budget_app: example-agents                        # [Mem] a bot app of this name exists
    budget_role: agents
    budget_limit_per_hour: 12500
    budget_per_hour: 11000                         # [G]
    budget_floor: 1500                             # [G]
    budget_consumers: [repo-agent-a, controller-agent, pr-workers]
    budget_on_floor: throttle
    budget_identity: agents-id

  # ---------- telemetry store (existing neutral log_sink, local form) ----------
  token-ledger:
    type: log_sink
    provider: tmux
    machine: localhost
    log_name: token-ledger
    log_retention_days: 365
    log_store: {kind: sqlite, path: /data/factory/tokens.db}   # [G] path; "beside the render DB" [B]
```

Generator rules:
- `harness` renders: the pinned forjar release that carries `forjar-agent`; hook registrations per account from infra hook config; the policy file set at pinned content hashes; the lane-model allowlist. No `install.sh`: the forjar binary is already on the host.
- `quorum` renders the allowlist file and the merge queue's entry config from one declaration.
- `model_server` on `apr` renders a `service` unit running `apr serve run` on the declared weights and port, a VRAM reservation, and a health and bench check. A server is listed as available to a quorum lane or as a fallback only when its admission receipt is present and matches the weights' checksum.
- `agent_pool` renders nothing that launches work. It renders the pool's limits into the fact file arbiter reads, and the launch template arbiter uses for a worker. Workers are started by arbiter, one work item each.
- `token_budget` renders limits and shares into the same fact file; `forjar-agent` reads it in-session for the model gate and fallback.
- `loop` expands to a neutral `workflow` plus schedule plus owner. Typed tasks: `agent_observe`, `harness_verify`, `server_observe`, `budget_observe`, `agent_spawn`, `agent_restart`, `order_append`, `checkout_ff`, `fact_write`, `andon_raise`. `loop_mode: shadow` logs every acting task and does nothing.
- `roster` is a pure function of the selected `agent` resources.
- Operator sessions (operator-session and the special projects) are declared with `agent_role: operator`, exempt from the model shape and restart [Mem].

Provider mapping:

| Neutral | tmux / apr (now) | kubernetes (later) | local |
|---|---|---|---|
| `harness` | forjar binary plus hook registrations plus policy files | Baked into the agent image by digest | Fake with scripted `verify` |
| `agent` | tmux server per socket | Pod, PVC, ConfigMap lane | Fake session |
| `agent_pool` | Headless processes or `apr code` processes launched by arbiter | Jobs from a queue | Fake workers |
| `quorum` | Allowlist file plus merge-queue config | Same | In-memory |
| `token_budget` | Fact file plus SQLite ledger | Same [G] | In-memory ledger |
| `model_server` | `apr serve` under systemd | Deployment with a GPU request | Fake server with scripted tokens per second |
| `loop` | Timer invoking forjar's runner | Runner pod | Runner in-process, virtual clock |
| `roster`, `checkout`, `order_channel`, `api_budget` | As rev 1: TSV file; working tree; Markdown plus JSONL plus pane; token wrapper | ConfigMap; sync container [G]; ordered queue; same | In-memory; temp repo; local queue; fake rate-limit API |

---

## 3. (b) Drift and read-back

| Class | Fields | Mechanism |
|---|---|---|
| Configuration drift | Harness version, hook registrations, policy file hashes, session exists, socket, model, account, working dir, lane hash, roster hash, checkout ref, model weights checksum, server unit and port, allowlist file | `state-query` canonical JSON, BLAKE3 against the lock |
| Health assertions | Harness verify verdict, live slot count, idle class, output rate, dirty age, unacked orders, API remaining, tokens spent against budget, server tokens per second, admission receipt validity, assignments per work item | Assertion mode; also spans for runtime monitors; not hashed |

| Field | Read | Confidence | Notes |
|---|---|---|---|
| Harness | `forjar agent verify` (replaces `verify.sh`): prints `verify: N/N OK`; strict parse; N equals `harness_verify_checks`. During migration with `harness_engine: prah`, prah's `verify.sh` is read the same way [B] | New code | Anything else, non-zero exit or timeout is UNMEASURED. A shrinking N is drift. |
| Hooks | Registrations in each account's Claude Code settings; the registered command resolves to the pinned forjar binary | Settings location and format: general knowledge, to verify | An unregistered hook, or one pointing at old shell, is drift. |
| Slot count, orchestrator singleton | Lock state written by the slot-lock hook, cross-checked against live processes | Lock location: not measured (prah today), ours after the port | Over cap or two orchestrators on one repo path is drift and an andon. A lock without a process is a stale-lock finding. |
| Session and socket | Enumerate every tmux server socket; `list-sessions`, `list-panes -a` with pane pid, path, activity time | tmux from general knowledge; to verify | `wrong_socket`; `unmanaged_session` for any harness session matching no declared agent. Covers the default-socket escape. |
| Model, as launched | `/proc/<pid>/cmdline` | to verify | Not enough alone. |
| Model, effective | `gen_ai.response.model` on the agent's most recent turn span in the ledger; fallback: the model gate's last measured value; fallback: newest assistant entry in the session transcript | Span source is new code; transcript fields to verify | The effective value decides. None readable is UNMEASURED. Catches Haiku against Sonnet. |
| Idle state | Time since the agent's last turn span; pane activity timestamp; hash of the last 40 lines of `capture-pane` | to verify | Classes `working`, `waiting_input`, `blocked_prompt`, `dead`, `unmeasured`. Must reproduce `pane-scan.sh` verdicts in shadow before replacing it. |
| Output rate | Turn spans per window (tokens out, tool calls); merged PRs, pushes, reviews, receipts from the webhook queue once W ships; orders acked | | [Mem] the metric is output per cop; a working cop with no PRs is a miss. Tokens spent with no external output is its own finding. |
| Token usage | Sum of `gen_ai.usage.*` over spans per account, pool, agent, model in the window, from SQLite | Attribute names to verify | Compared to `tbudget_*`. Conservation check in UC-12. |
| Model server | Process and port; weights checksum against the `model` resource; `apr bench` tokens per second against the floor; VRAM reserved via `apr gpu`; admission and parity receipt bound to that checksum | `apr` verb outputs not measured | A server whose weights changed since admission is not admitted. |
| Assignments | arbiter's assignment journal: per work item, assigned agent or worker, lease, release | Journal format is a proposal [G]; arbiter not read | Forjar reads only; it never assigns. |
| Checkout | `git status --porcelain=v2`, `rev-parse`, `rev-list --count`; first-seen-dirty stamp | [R] gitenv | |
| Order channel | Journal length, last id, ack file, prefix hash of the Markdown file | [G] | |
| API budget | `GET /rate_limit` per installation token plus wrapper counters | to verify | |

Rules: a failed read is `Err` and becomes UNMEASURED; UNMEASURED blocks restart, spawn, lane use and fallback for that resource and raises a scoped andon after two consecutive ticks; unmanaged extras are drift; observed values go into the observed RDF graph and the same shapes run on it.

---

## 4. Quorum, scheduling, token usage, monitoring, local models

### 4.1 Quorum

| Item | Design |
|---|---|
| Lanes | At least 3, each with a declared model. No two lanes on one model. No lane on the author's model [B]. |
| Local third lane | One lane may be served by a `model_server`. It counts only while the server's admission is valid (4.5). |
| Receipt | One machine-checkable form carrying `author_model` and a model per lane, bound to repo, PR and head SHA. forjar already checks such a form in shell [R]; the prah check is the second copy. The port produces one Rust predicate in `forjar-agent`, called by the in-session lint, the merge queue entry (C-25) and gate E. |
| Out-of-quota lane | The lane falls back to the declared local server if admitted. The receipt records the fallback. If the fallback would put two lanes on one model, the quorum is incomplete, not passed. |
| Independence beyond model ids | A lane does not read another lane's verdict before posting its own [G]. Checked from span timestamps and receipt order, not from trust. |
| Capability caveat | Whether a 0.6B model gives a useful review is not measured. Parity is the admission test [B]; what parity compares and its pass mark are not measured. |

### 4.2 Multi-agent scheduling

| Item | Design |
|---|---|
| Single scheduler | The arbiter daemon assigns every work item [B]. `pool_scheduler` must be `arbiter` on every pool; shape U12 rejects a second scheduler. |
| Inputs to arbiter | Per-PR ordered queues (FJ-SERVERLESS-001 13 item 1); the fact file forjar renders: pools with min and max, slot cap, token budgets with remaining, API budgets with remaining, admitted model servers, routing and quota policy paths; `LOOP-STATE.json` from `sense`. |
| Outputs from arbiter | Assignment journal: `{work_item, assignee, pool, model, lease_until, assigned_at}` then `{work_item, released|done|expired}`. Proposed format [G]. |
| What forjar does | Declares, renders, observes, and monitors the journal against UC-09 and UC-11. It launches nothing in a pool. It restarts dead long-lived cops through `supervise`. |
| controller-agent | Audits arbiter's decisions and handles exceptions [B]. Its orders arrive on `orders-arbiter`. |
| Workers | One work item per session [B]. A worker's lease expiring without a result returns the item to its queue exactly once. |

### 4.3 Token usage and budgets

| Item | Design |
|---|---|
| Unit | One span per agent turn [B]. |
| Attributes | GenAI conventions, names to verify: `gen_ai.operation.name`, `gen_ai.request.model`, `gen_ai.response.model`, `gen_ai.usage.input_tokens`, `gen_ai.usage.output_tokens`. Cached tokens: convention name to verify; until then `fj.usage.cached_input_tokens`. Ours: `fj.cost_usd`, `fj.account`, `fj.agent`, `fj.pool`, `fj.work_item`, `fj.pr`, `fj.lane`, `fj.host`. |
| Source, Claude Code sessions | Preferred: Claude Code's own OpenTelemetry export if it gives per-turn token counts (general knowledge that an export exists; per-turn detail to verify). Otherwise a `forjar agent hook` on the turn-end event reading the usage block from the transcript (fields to verify). |
| Source, local models | Token counts from `apr serve` responses or `apr` logs: not measured. |
| Cost | Tokens times a price table in infra policy. Local models priced at zero or at an energy figure [G]. |
| Budgets | `token_budget` per account, pool, agent or model server: limit per window, floor, shares, action at floor (`throttle`, `route_to_local`, `andon`). The account limits and windows are not measured, and [Mem] the owner said on 25 Nov the 5-hour window is gone; the YAML placeholders must be replaced by measured values before stage 1 can pass. |
| Enforcement | Two places: arbiter never assigns work whose estimated cost exceeds the remaining budget; the in-session model gate refuses a turn class when the budget is at its floor and routes to the fallback. UC-09 covers both. |

### 4.4 Monitoring

| Item | Design |
|---|---|
| Path | Agent turn spans, loop step spans and order spans go by OTLP to the OpenTelemetry Collector on the lab host (FJ-SERVERLESS-001 decision 10). |
| Split | AWS traces (webhook pipeline, merge queue functions) forward to X-Ray. Agent, loop and token spans stay local [B]. Trace ids are shared, so a PR's webhook trace and the agent turns that handled it can be joined in SQLite by `fj.pr`. |
| Store | SQLite on the lab RAID beside the render DB [B]. The stock collector has no SQLite exporter that I know of (to verify), so: collector file exporter writes OTLP JSON lines to the RAID; `forjar` ingests them into SQLite under the existing `db` feature [R]. One writer. |
| Tables | `turn(span_id, trace_id, ts, agent, pool, account, model, in_tok, out_tok, cached_tok, cost_usd, work_item, pr, lane)`, `budget_window(budget, window_start, limit, spent)`, `assignment`, `loop_decision`, `drift_finding`, `andon`. [G] schema. |
| Dashboard | Local only, WASM, own tooling [Mem]. Views: tokens and cost per account, agent and model per hour; budget remaining; output per cop against tokens spent; idle and restart timeline; quorum lanes per PR with models; local server tokens per second and admission state; open andons. |
| Replica | [Mem] the factory DB syncs read-only to the NAS. The token DB follows the same path. |
| Loss | A collector or ingest outage makes token readings UNMEASURED. Budgets then fall back to the wrapper's own counters; if those are also missing, new assignments to that budget stop and a scoped andon is raised. |

### 4.5 Local models

| Role [B] | How it is declared | Gate |
|---|---|---|
| Third quorum lane | `quorum_lanes` entry with `local: true`, `via: <model_server>` | Admission: probe, admit, parity receipt bound to the weights checksum (UC-10) |
| Quota fallback | `tbudget_fallback`, `quorum_fallback_when_lane_out_of_quota` | Same admission; fallback must not break lane distinctness |
| Cheap work: summaries, triage, log digests | `server_roles: [cheap_work]`; routing policy class to server | Server healthy and above the bench floor |
| Coding workers on small tickets | `agent_pool` with `pool_kind: apr_code` | Class `small` only; same receipt and trailer rules as any author; its PRs go through the same quorum, with the local model excluded from lanes as the author's model |

Open measurements: whether `apr serve` exposes an OpenAI-compatible API [B: not measured]; whether `apr code` talks to a running server or loads weights itself; how `apr gpu` reserves VRAM and whether two servers can share a card; what parity compares. Until the API is known, `server_api: unknown` and clients are behind a `ModelServerApi` trait with one adapter to write after measurement.

---

## 5. (c) Shapes and contracts

### 5.1 SHACL shapes (`shapes/usf.ttl`), 15

Validator subset as FJ-SERVERLESS-001 3.2. The planner materialises derived facts (about 35 predicates, each named in the shapes below with a boolean or count). Observed-graph shapes are suffixed `o`.

```turtle
fj:U01_AgentDeclared a sh:NodeShape ; sh:targetClass fj:Agent ;
  sh:property [ sh:path fj:harness ; sh:minCount 1 ; sh:maxCount 1 ; sh:class fj:Harness ] ;
  sh:property [ sh:path fj:account ; sh:minCount 1 ; sh:maxCount 1 ] ;
  sh:property [ sh:path fj:lane ; sh:minCount 1 ; sh:pattern "LANE\\.md$" ] ;
  sh:property [ sh:path fj:laneFileExists ; sh:hasValue true ] ;
  sh:or ( [ sh:property [ sh:path fj:role ; sh:hasValue "operator" ] ]
          [ sh:property [ sh:path fj:model ; sh:minCount 1 ; sh:maxCount 1 ] ;
            sh:property [ sh:path fj:modelAllowed ; sh:hasValue true ] ] ) .     # in models.tsv
fj:U01o_AgentMatches a sh:NodeShape ; sh:targetClass fj:ObservedAgent ;
  sh:property [ sh:path fj:modelMatches ; sh:hasValue true ] ;
  sh:property [ sh:path fj:socketMatches ; sh:hasValue true ] .

fj:U02_AgentPlacement a sh:NodeShape ; sh:targetClass fj:Agent ;
  sh:property [ sh:path fj:workspaceOnRaid ; sh:hasValue true ] ;
  sh:property [ sh:path fj:socket ; sh:minCount 1 ; sh:maxCount 1 ; sh:pattern "^[a-z0-9][a-z0-9-]*$" ] ;
  sh:property [ sh:path fj:socketIsDefault ; sh:hasValue false ] .

fj:U03_OneRestarterAndBounds a sh:NodeShape ; sh:targetClass fj:Agent ;
  sh:or ( [ sh:property [ sh:path fj:role ; sh:hasValue "operator" ] ]
          [ sh:property [ sh:path fj:restarterCount ; sh:hasValue 1 ] ;
            sh:property [ sh:path fj:orchestratorsOnRepoPath ; sh:hasValue 1 ] ;
            sh:property [ sh:path fj:outputWithinSeconds ; sh:minCount 1 ; sh:minInclusive 300 ; sh:maxInclusive 14400 ] ;
            sh:property [ sh:path fj:priority ; sh:in ( "p0" "normal" ) ; sh:minCount 1 ] ;
            sh:property [ sh:path fj:state ; sh:in ( "active" "parked" "retired" ) ; sh:minCount 1 ] ] ) .

fj:U04_RosterGeneratedAndComplete a sh:NodeShape ; sh:targetClass fj:Roster ;
  sh:property [ sh:path fj:generated ; sh:hasValue true ] ;
  sh:property [ sh:path fj:member ; sh:minCount 1 ; sh:class fj:Agent ] ;
  sh:property [ sh:path fj:handEditedRow ; sh:maxCount 0 ] ;
  sh:property [ sh:path fj:agentsOutsideAnyRoster ; sh:hasValue 0 ] .

fj:U05_LoopSingleOwnerScheduled a sh:NodeShape ; sh:targetClass fj:Loop ;
  sh:property [ sh:path fj:ownerCount ; sh:hasValue 1 ] ;
  sh:property [ sh:path fj:everySeconds ; sh:minCount 1 ; sh:minInclusive 60 ; sh:maxInclusive 86400 ] ;
  sh:property [ sh:path fj:mode ; sh:in ( "shadow" "act" ) ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:input ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:inputMaxAgeOk ; sh:hasValue true ] ;
  sh:property [ sh:path fj:handlesFailure ; sh:hasValue true ] .

fj:U06_CheckoutCleanDeclared a sh:NodeShape ; sh:targetClass fj:Checkout ;
  sh:property [ sh:path fj:clean ; sh:hasValue true ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:dirtyMaxSeconds ; sh:minCount 1 ; sh:maxInclusive 3600 ] ;
  sh:property [ sh:path fj:ffPolicy ; sh:hasValue "ff_only" ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:onDirty ; sh:hasValue "refuse_and_andon" ] ;
  sh:property [ sh:path fj:writerCount ; sh:hasValue 1 ] ;
  sh:property [ sh:path fj:prWithinSeconds ; sh:minCount 1 ; sh:maxInclusive 3600 ] .
fj:U06o_CheckoutDirtyAge a sh:NodeShape ; sh:targetClass fj:ObservedCheckout ;
  sh:property [ sh:path fj:dirtyAgeSeconds ; sh:maxInclusive 3600 ] .

fj:U07_OrderChannelAppendOnlyAcked a sh:NodeShape ; sh:targetClass fj:OrderChannel ;
  sh:property [ sh:path fj:appendOnly ; sh:hasValue true ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:consumer ; sh:minCount 1 ; sh:maxCount 1 ; sh:class fj:Agent ] ;
  sh:property [ sh:path fj:writer ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:ackTimeoutSeconds ; sh:minCount 1 ; sh:minInclusive 60 ; sh:maxInclusive 3600 ] ;
  sh:property [ sh:path fj:onUnacked ; sh:hasValue "andon" ] .

fj:U08_AppRoleAndBudget a sh:NodeShape ; sh:targetClass fj:ApiBudget ;
  sh:property [ sh:path fj:roleAppCount ; sh:hasValue 1 ] ;                     # one App per role
  sh:property [ sh:path fj:appRoleCount ; sh:hasValue 1 ] ;                     # one role per App
  sh:property [ sh:path fj:role ; sh:in ( "keeper" "merge" "agents" "webhook" ) ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:perHour ; sh:minCount 1 ; sh:lessThanOrEquals fj:limitPerHour ] ;
  sh:property [ sh:path fj:floorPlusOne ; sh:lessThanOrEquals fj:perHour ] ;
  sh:property [ sh:path fj:floor ; sh:minCount 1 ; sh:minInclusive 1 ] ;
  sh:property [ sh:path fj:identity ; sh:minCount 1 ; sh:class fj:ServiceIdentity ] .

fj:U09_HarnessPinnedHookedCapped a sh:NodeShape ; sh:targetClass fj:Harness ;
  sh:property [ sh:path fj:engine ; sh:in ( "forjar-agent" "prah" ) ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:version ; sh:minCount 1 ; sh:maxCount 1 ; sh:pattern "^[0-9]+\\.[0-9]+\\.[0-9]+$" ] ;
  sh:property [ sh:path fj:verifyChecks ; sh:minCount 1 ; sh:minInclusive 1 ] ;
  sh:property [ sh:path fj:hookCount ; sh:minInclusive 3 ] ;
  sh:property [ sh:path fj:hookFailure ; sh:in ( "closed" "open" ) ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:slotCap ; sh:minCount 1 ; sh:minInclusive 1 ; sh:maxInclusive 64 ] ;
  sh:property [ sh:path fj:orchestratorScope ; sh:hasValue "repo_path_per_host" ] ;
  sh:property [ sh:path fj:policyFilesPinned ; sh:hasValue true ] ;             # every policy path resolves and is hashed
  sh:property [ sh:path fj:policyHasSecretPattern ; sh:hasValue false ] .
fj:U09o_HarnessVerified a sh:NodeShape ; sh:targetClass fj:ObservedHarness ;
  sh:property [ sh:path fj:verifyOk ; sh:hasValue true ; sh:minCount 1 ] .

fj:U10_QuorumIndependent a sh:NodeShape ; sh:targetClass fj:Quorum ;
  sh:property [ sh:path fj:lanesMin ; sh:minInclusive 3 ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:laneCount ; sh:minInclusive 3 ] ;
  sh:property [ sh:path fj:laneModelsDistinct ; sh:hasValue true ] ;
  sh:property [ sh:path fj:laneModelsAllowed ; sh:hasValue true ] ;
  sh:property [ sh:path fj:excludeAuthorModel ; sh:hasValue true ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:waiver ; sh:hasValue false ] ;
  sh:property [ sh:path fj:localLaneCount ; sh:maxInclusive 1 ] ;
  sh:property [ sh:path fj:localLanesRequireAdmission ; sh:hasValue true ] ;
  sh:property [ sh:path fj:receiptBindsHeadSha ; sh:hasValue true ] ;
  sh:property [ sh:path fj:trailer ; sh:hasValue "Pmat-Ticket" ] .

fj:U11_RoutingWithinPolicy a sh:NodeShape ; sh:targetClass fj:Harness ;
  sh:property [ sh:path fj:routedModelsAllowed ; sh:hasValue true ] ;           # every model in routing is in models.tsv
  sh:property [ sh:path fj:routedClassesHaveBudget ; sh:hasValue true ] ;       # every class resolves to a token_budget
  sh:property [ sh:path fj:quorumSatisfiableForEveryAuthorModel ; sh:hasValue true ] ;   # 3 lanes remain after excluding the author
  sh:property [ sh:path fj:oneTicketPerSession ; sh:hasValue true ] ;
  sh:property [ sh:path fj:sessionModel ; sh:hasValue "measured" ] .

fj:U12_PoolBoundedSingleScheduler a sh:NodeShape ; sh:targetClass fj:AgentPool ;
  sh:property [ sh:path fj:schedulerCount ; sh:hasValue 1 ] ;
  sh:property [ sh:path fj:scheduler ; sh:hasValue "arbiter" ] ;
  sh:property [ sh:path fj:poolMin ; sh:minCount 1 ; sh:lessThanOrEquals fj:poolMax ] ;
  sh:property [ sh:path fj:poolMax ; sh:minCount 1 ; sh:minInclusive 1 ] ;
  sh:property [ sh:path fj:poolsFitSlotCap ; sh:hasValue true ] ;
  sh:property [ sh:path fj:workQueueOrderedPerPr ; sh:hasValue true ] ;
  sh:property [ sh:path fj:oneItemPerWorker ; sh:hasValue true ] ;
  sh:property [ sh:path fj:leaseSeconds ; sh:minCount 1 ; sh:minInclusive 60 ] ;
  sh:property [ sh:path fj:assignmentJournal ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:tokenBudget ; sh:minCount 1 ; sh:maxCount 1 ; sh:class fj:TokenBudget ] .

fj:U13_TokenBudgetDeclared a sh:NodeShape ; sh:targetClass fj:TokenBudget ;
  sh:property [ sh:path fj:windowSeconds ; sh:minCount 1 ; sh:minInclusive 60 ] ;
  sh:property [ sh:path fj:limitTokens ; sh:minCount 1 ; sh:minInclusive 1 ] ;  # zero placeholders fail here
  sh:property [ sh:path fj:floorTokens ; sh:minCount 1 ; sh:lessThanOrEquals fj:limitTokens ] ;
  sh:property [ sh:path fj:sharesSumAtMostOne ; sh:hasValue true ] ;
  sh:property [ sh:path fj:onFloor ; sh:in ( "throttle" "route_to_local" "andon" ) ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:fallbackDeclaredIfRouted ; sh:hasValue true ] ;
  sh:property [ sh:path fj:tolerance ; sh:minCount 1 ; sh:maxInclusive 0.1 ] .
fj:U13b_EveryConsumerBudgeted a sh:NodeShape ; sh:targetClass fj:Agent ;
  sh:or ( [ sh:property [ sh:path fj:role ; sh:hasValue "operator" ] ]
          [ sh:property [ sh:path fj:tokenBudget ; sh:minCount 1 ; sh:maxCount 1 ; sh:class fj:TokenBudget ] ] ) .

fj:U14_ModelServerAdmittedLocal a sh:NodeShape ; sh:targetClass fj:ModelServer ;
  sh:property [ sh:path fj:bind ; sh:hasValue "127.0.0.1" ] ;                   # lab-LAN bind is an explicit override, listed in plan output
  sh:property [ sh:path fj:port ; sh:minCount 1 ; sh:minInclusive 1024 ; sh:maxInclusive 65535 ] ;
  sh:property [ sh:path fj:model ; sh:minCount 1 ; sh:maxCount 1 ; sh:class fj:Model ] ;
  sh:property [ sh:path fj:modelHasChecksum ; sh:hasValue true ] ;
  sh:property [ sh:path fj:vramMb ; sh:minCount 1 ; sh:minInclusive 1 ] ;
  sh:property [ sh:path fj:vramFitsHost ; sh:hasValue true ] ;
  sh:property [ sh:path fj:benchMinTokS ; sh:minCount 1 ; sh:minInclusive 10 ] ;
  sh:property [ sh:path fj:admissionRequiredForGatedRoles ; sh:hasValue true ] ;   # quorum_lane, quota_fallback need probe, admit, parity
  sh:property [ sh:path fj:tokenBudget ; sh:minCount 1 ; sh:class fj:TokenBudget ] .
fj:U14o_ServerAdmitted a sh:NodeShape ; sh:targetClass fj:ObservedModelServer ;
  sh:property [ sh:path fj:admissionMatchesChecksum ; sh:hasValue true ] ;
  sh:property [ sh:path fj:benchAtOrAboveFloor ; sh:hasValue true ] .

fj:U15_TelemetryDeclared a sh:NodeShape ; sh:targetClass fj:Harness ;
  sh:property [ sh:path fj:telemetrySpans ; sh:hasValue "gen_ai" ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:telemetryCollector ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:telemetryStore ; sh:minCount 1 ; sh:class fj:LogSink ] ;
  sh:property [ sh:path fj:telemetryStoreOnRaid ; sh:hasValue true ] ;
  sh:property [ sh:path fj:telemetryExportsOffLan ; sh:hasValue false ] .       # agent spans never leave the lab; X-Ray is for AWS traces
```

Diff shapes at stage 4: no plan may remove a restarter from an active agent, raise `dirtyMaxSeconds`, drop a channel's ack, lower an API or token floor, lower `lanesMin`, set `waiver`, remove a hook, lower `verifyChecks`, add a second scheduler, add a local lane without an admission receipt, raise a token limit without a measured-limit note, or move a path in `checkout_canary_paths` live without a canary record (U19, via N17).

Shape to incident or rule:

| Shape | Encodes |
|---|---|
| U01, U01o | Cop on Haiku while the roster said Sonnet [B] |
| U02 | Default-socket escape [B]; RAID for fleet work [Mem] |
| U03 | Two restart scripts with blind spots [B]; one orchestrator per repo path per host [B] |
| U04 | Hand-kept TSV |
| U06 | Keeper checkout dirty 12 hours; deploy overwrote live edits [B]; U18 |
| U08 | Three Apps, one exhausted [B] |
| U09 | Harness pin, hooks, slot cap [B]; "no secrets in forjar" extended to policy files |
| U10, U11 | Three lanes, none on the author's model [B]; local lane only after admission [B]; a routing table that makes quorum impossible |
| U12 | arbiter is the single scheduler [B]; one ticket per session [B] |
| U13 | Declared budgets [B]; unmeasured limits cannot pass as zero |
| U14 | Admission plus parity [B]; bench floor 10 tok/s [B] |
| U15 | GenAI spans to local SQLite; X-Ray only for AWS [B] |

### 5.2 pv contracts, 12

Each contract file sits beside the code it binds [B]: engine contracts in `crates/forjar-agent/contracts/`, loop and resource contracts in forjar `contracts/usf/`, policy contracts (values) in infra. Stated on the neutral model; checked on `local` at build, in shadow at canary, on journals and spans at runtime. Whether `pv validate` accepts behaviour contracts remains FJ-SERVERLESS-001 risk 13.

| Id | Lives | Type | Proves | Build-time check | Canary or runtime check |
|---|---|---|---|---|---|
| UC-01 agent liveness | forjar | `liveness`, `bound` | An `active` agent with a non-empty ticket source produces external output within `agent_output_within_s`, or within that plus two ticks it was reported idle to arbiter, restarted, or raised as an andon | Property test over generated histories, virtual clock | "Last output" per agent; scoped andon |
| UC-02 restart is single and safe | forjar | `mutual_exclusion`, `precondition` | At most one restart of an agent in flight; no two loops restart one agent; none inside the cooldown; daily cap then retire and escalate. Restart or spawn only on a fresh observation with class `dead`, misconfigured, or over the restart threshold; `working` and `unmeasured` never restart | Kani on lease and cooldown; property test with two racing loops and with stale snapshots | Restart spans never overlap; replay shows zero restarts of agents with output in the prior window |
| UC-03 no lost order | forjar | `conservation`, `idempotency` | Every appended order ends acknowledged or escalated; ids strictly increase; the file at time t is a byte prefix of any later file; one id delivered twice has one effect | Property test with crash and duplicate delivery; reuses the C-03 model | N in, N acked or escalated; prefix hash |
| UC-04 checkout: live edit to PR, progress, no loss | forjar | `liveness`, `conservation`, `ordering` | Every dirty interval of a declared-clean checkout has a PR with that diff within 3600 s or an andon by then (U18). Clean and behind reaches the ref within two ticks. Dirty or diverged never moves and no local byte is overwritten; a deploy over a file that differs from the last deploy refuses. Canary paths move only after a canary pass for that revision (U19, reusing C-11) | Property tests over pushes, edits and capture schedules on a temp repo | Dirty-age gauge; sandbox canary; replay of 2-3 Dec flags the 12-hour case at minute 60 |
| UC-05 API budget floor | forjar | `invariant`, `bound` | Non-keeper consumers cannot draw on the keeper App; a consumer at its floor is throttled; the keeper is never paused by budget | Property test on the token wrapper with a fake rate-limit API | Remaining per App per tick; keeper pause count zero |
| UC-06 declared equals running | forjar and `forjar-agent` | `equivalence`, `idempotency`, `bound` | Roster equals `render(select(agents))` and round-trips. After apply, harness verify is exactly N of N at the declared version with every hook registered in every account; a second apply makes zero writes and zero spawns. Live slots never exceed the cap and at most one orchestrator holds a repo path, as seen from outside even if the hook is absent | Golden against today's `cops.tsv`; fake harness under failure injection (partial registration, `3/4 OK`, timeout); a mutant that removes the hook is caught by the outside reader | Post-apply re-plan shows no change; slot gauge per tick |
| UC-07 loops: non-overlap, deadman, shadow, replay | forjar | `mutual_exclusion`, `liveness`, `determinism` | Runs of one loop never overlap; a tick missed by two intervals is detected off-host; in `shadow` mode no acting task has any effect; the same roster, observation and order history give the same decision log | Property test with slow steps; shadow mode issues zero adapter writes; golden replay of one recorded day | Tick spans; nightly replay against the live log; shadow report |
| UC-08 quorum independence | `forjar-agent` | `invariant`, `soundness` | A receipt passes only if it has at least `lanes_min` lanes, each lane's model is in the allowlist, no two lanes share a model, no lane's model equals the author's model, each lane verdict is bound to the same repo, PR and head SHA, and no waiver key exists. A changed head SHA voids the receipt. No lane's verdict was written after it could read another's [G: measured from timestamps] | Property test over generated receipts: every single-field corruption fails; exhaustive over author model against lane set | Merge queue entry and gate E call this predicate (C-25); runtime: merges without a passing receipt is zero |
| UC-09 routing never exceeds a budget | `forjar-agent` and forjar | `bound`, `invariant` | For every assignment and every turn, spent plus the estimated cost is at most the limit of every budget it draws on; below the floor only classes allowed at the floor run; at the floor the route is the declared fallback or a wait, never an overdraw; the model chosen is one the policy allows for that class | Property test over generated queues, budgets and policy tables with the engine as a pure function; Kani on the comparison | Runtime on spans and the assignment journal: windows with spent above limit is zero |
| UC-10 local lane only after admission | `forjar-agent` | `precondition`, `soundness` | A model server is used as a quorum lane or a quota fallback only while a parity receipt exists, names the weights checksum now served, was produced by `admit` after `probe`, and the server is at or above the bench floor. Changed weights, an expired receipt or an UNMEASURED server means not admitted | Property test over receipt and server states; every way of invalidating the receipt removes the lane | Canary: swap the weights file, the lane drops within one tick. Runtime: lane spans whose server lacked a valid receipt is zero |
| UC-11 each work item assigned once | forjar (monitor) and arbiter (owner) | `mutual_exclusion`, `conservation` | At any time a work item has at most one live lease; every queued item ends in exactly one of done, released back once per lease expiry, or cancelled; no worker holds two items; no item is assigned by anything other than the declared scheduler | Property test on a model scheduler with duplicate, late and reordered events and with scheduler crash and restart | Runtime on the assignment journal: overlapping leases per item is zero; orphaned items older than a lease are an andon |
| UC-12 token accounting conserves | forjar | `conservation` | Per budget and window, the ledger total equals the sum of turn spans; every span names an agent or pool, an account and a model; and the ledger total agrees with an independent total (transcript usage sums for Claude sessions, `apr` counts for local) within `tbudget_tolerance`. A gap above tolerance is UNMEASURED for that window, never "under budget" | Property test on the ingest: duplicate, late and out-of-order spans do not change totals; a dropped span is detected by the independent total | Runtime per window; replay of a recorded day reproduces the ledger exactly |

Related contract owned by FJ-SERVERLESS-001: C-25 (no merge without the receipt and trailer). Its predicate is UC-08's.

Stage binding: UC-01: 3, 6, 7. UC-02: 3, 6, 7. UC-03: 3, 5, 6, 7. UC-04: 3, 6, 7. UC-05: 3, 7. UC-06: 3, 5, 7. UC-07: 3, 6, 7. UC-08: 3, 6, 7. UC-09: 3, 7. UC-10: 3, 6, 7. UC-11: 3, 7. UC-12: 3, 5, 7.

---

## 6. (d) The enforcement chain applied to the factory

| Stage | Artifact checked | Shapes or contracts | What blocks | Falsifier | Local command |
|---|---|---|---|---|---|
| 1 Author | Per-host YAML and the infra policy files as author graph | U01 to U15 | `forjar validate` exits non-zero | One bad input per shape: unknown model, workspace on root, socket `default`, two restarters, App with two roles, two lanes on one model, `waiver: true`, routing that leaves fewer than 3 lanes for some author model, second scheduler, zero token limit, server bound to 0.0.0.0, local lane without admission, a token-like string in a policy file | `forjar validate --shapes -f fleet/hosts/host-a.yaml` |
| 2 Render | Launch lines, timer units, roster, hook registrations, allowlist, fact file for arbiter, server unit, rendered workflows | Launch line carries socket, account dir, model; allowlist equals the quorum lanes; fact file equals declared pools and budgets; server unit binds as declared; C-13 for loops | Render fails, no plan sealed | Hand-edited launch line without `-L` rejected; a renderer mutation that drops a hook, a budget or the catch-to-andon is caught | `forjar plan --rendered --shapes` |
| 3 Build | `forjar-agent` (slot lock, model gate, receipt check, lint, routing engine, admission check), loop decide functions, wrappers, ledger ingest | UC-01 to UC-12 as property tests and Kani harnesses; mutants gate; forjar's own gates on the crate | Build gate fails | Seeded mutants must die: accept a lane on the author's model, accept two lanes on one model, accept `3/4 OK`, restart on UNMEASURED, overdraw at the floor, admit after a weights change, double-assign, drop a span silently, act in shadow | `make contracts` |
| 4 Pre-apply | Plan diff as RDF | Shapes on the after-state plus diff shapes | `forjar apply` refuses; no skip flag | A plan that lowers `lanes_min`, removes a hook, adds a scheduler, lowers a floor or moves a runner path live without a canary record is refused | `forjar apply --dry-run` |
| 5 Post-apply | Observed graph | U01o, U06o, U09o, U14o; UC-03, UC-06, UC-12 | Apply fails; resource not converged; scoped andon | Found on next read: hook unregistered, session on the default socket, model switched in-session, TSV row hand-edited, weights replaced, allowlist hand-edited | `forjar drift --shapes` |
| 6 Canary | A new harness version, agent, loop, model server or quorum change before it replaces the old | Harness: one canary agent passes verify, writes a receipt that passes UC-08, emits spans that reconcile (UC-12). Server: probe, admit, parity, bench (UC-10). Loop: shadow k ticks equal to replay, no restart of a working agent | The old version, script or lane set stays in charge | A harness whose verify prints fewer checks, a server below the bench floor, a loop that restarts a busy fake agent, a quorum change that admits an author-model lane: none promote | `forjar canary --provider local -f fleet/hosts/host-a.yaml` |
| 7 Runtime | Loop-state, order and assignment journals; turn spans in SQLite | UC-01 to UC-12 as monitors where bound | Scoped andon; applies touching that resource and its dependents refuse until cleared with a logged reason. An andon on a budget stops new assignments to it; on a model server, removes it from lanes and fallbacks | Replaying the recorded 2-3 Dec days trips each andon; replaying a synthetic day with a double assignment and a budget overdraw trips UC-11 and UC-09 | `forjar watch-contracts --from state/usf/` |

Andon scope is per resource and dependents. Proposed exception [G]: an andon on `supervise` must not stop it spawning missing agents. Clearing: supervisor or controller-agent with a logged reason ([Mem] The owner signs nothing).

---

## 7. Merge queue entry: receipt and trailer

| Item | Rule |
|---|---|
| Entry | A PR enters only with a receipt that passes UC-08 and a `Pmat-Ticket:` trailer (FJ-SERVERLESS-001 section 18; C-25). |
| One predicate | `forjar_agent::quorum::check(receipt, pr, policy)` in Rust. Callers: in-session receipt lint, merge queue entry, `scripts/quorum-store-gate.sh` and gate E (which shrink to a call). The prah copy and the forjar shell copy [R] both go. |
| One declaration | Lane models come from the `quorum` resource; forjar renders the allowlist the gates read. |
| Local lane | Accepted only with a valid admission at the time the lane ran (UC-10); the receipt records the server and the weights checksum. |
| Bootstrap | forjar's own PRs are gated by this predicate. Gate E runs the predicate from the previous released forjar, not from the PR under test [G]. |
| Shape number | `N22` is taken twice in the remote spec. Q3. |
| Receipt form | Recommend the store form (`author_model`, model per lane, head SHA) as the predicate's input and the branch file as evidence. Only one of the 189 branch receipts was opened. Q5. |

---

## 8. (e) Local replay and shadow run

### 8.1 Replay inputs

| Input | Source today | State |
|---|---|---|
| Observation history | `LOOP-STATE.json` every 5 min [B] | Overwrite or history: not measured. The journal PR (I03) lands first. Schema not measured. |
| Pane verdicts | `pane-scan.sh` output [B] | Format and retention not measured. |
| Orders | `handoff/<cop>/ORDERS.md` and inbox files [B] | Format and timestamps not measured; untimed entries ordered by position and flagged. |
| Roster history | `cops.tsv` in git | Available. |
| Actual actions | Script logs; `handoff/supervisor/ACTIONS.log` [Mem] | Script logs not measured. Fallback: infer from the next observation. |
| Assignments | arbiter's journal | Does not exist in the proposed form yet [G]. |
| Turn spans | SQLite ledger | Does not exist yet. |
| GitHub events | Webhook queue journal once W ships | Until then output-rate checks read "not measured" for that day. |

### 8.2 Commands

| Command | Does |
|---|---|
| `forjar local fleet import --loop-state <dir> --orders <dir> --roster-git <repo> --spans <db> --assignments <file> --day 2026-12-02 --out day.fjr` | One neutral history file, content hash per record |
| `forjar local fleet replay --history day.fjr -f fleet/hosts/host-a.yaml` | Runs `sense`, `supervise`, `keeper-ff` on the local runner under a virtual clock with fakes fed from history; emits decisions, spans, violations. Re-runs the routing and budget engine over the day's work items and compares with the recorded assignments (UC-09, UC-11). Recomputes the ledger (UC-12). |
| `forjar local fleet diff --decisions decisions.jsonl --actual actions.jsonl` | Per agent per tick: declared loop decided X, scripts did Y |
| `forjar watch-contracts --from day.fjr` | Stage 7 monitors over the day |

### 8.3 Shadow run

| Step | Rule |
|---|---|
| Both decide | Old timers keep acting. New loops run with `loop_mode: shadow`: same schedule, real read-back, every acting task logged and inert (UC-07). |
| Compare | Per agent per tick: agree; new acts and old does not; old acts and new does not; both act differently. |
| Intended differences | `relocate` for default-socket sessions and `restart` on model mismatch, where the old scripts did nothing. Listed as intended. Also: the old scripts nudge idle cops; the new loop reports idle to arbiter instead. |
| Exit | Consecutive days [G: 3 for the read-only pair, 7 for the two that act] with every difference classified or fixed, zero "new would restart a working agent", and replay of each shadow day reproducing the shadow decisions. |
| Cutover | One script at a time: loop to `act`, that script's timer `state: absent` in the same apply, file kept 7 days, then deleted. Order: `pane-scan.sh` and `fleet-sense.sh`, then `never-stop.sh`, then `cop-restart.sh`. |
| Rollback | One YAML revert. |
| Harness engine | The same pattern per host for `harness_engine: prah` to `forjar-agent`: forjar-agent hooks registered in report-only mode beside prah's, verdicts compared per hook call, then switched. |

### 8.4 Acceptance fixture

| Incident [B] | Expected replay finding |
|---|---|
| Cops in the default socket never restarted | `unmanaged_session` or `wrong_socket` on the first tick; `relocate` |
| Cop on Haiku against Sonnet | `modelMatches false` on the first tick after the switch; `restart` |
| Keeper checkout dirty 12 hours | UC-04 violation at minute 60; andon; `hold` with reason `dirty` after |
| Deploy overwrote live-edited token scripts | UC-04 refusal at the deploy step |
| One App exhausted | UC-05: the consumer that drained it is named; keeper unaffected in the replayed design |

Whether the recorded data for 2-3 Dec holds sockets and models: not measured. If not, the fixture is hand-built and labelled synthetic. Replay reproduces decisions, not what an agent would have written.

---

## 9. Where things live: fate table

Counts [B]: prah main `<commit>`: tests 2,186 files, docs 405, crates 153 files (108 `.rs`), skills 83, contracts 26, scripts 23, hooks 4, 303 shell files. The repo was not read; items not named in the rulings get a rule and a [G]. The measurement PR lists every file with its fate.

### 9.1 prah (retired)

| Item | Fate | Destination | Note |
|---|---|---|---|
| `crates/prah-core` | **Moves** | forjar `crates/forjar-agent` (public) | Ruling. Ported to forjar's gates. |
| `crates/prah-lint` | **Moves** | `forjar-agent` (receipt lint, trailer lint) | Ruling. |
| `crates/prah-exec`, generic parts: slot lock, model gate, quorum receipt check | **Moves** | `forjar-agent` | Ruling. Receipt check merges with forjar's shell gate into one predicate. |
| `crates/prah-exec`, fleet-specific parts | **Deleted**, or values to infra policy | infra `fleet/policy/` | Which parts are fleet-specific: not measured. |
| `crates/prah-lanes` (`lanes local probe|admit|review`, parity receipt) | **Moves** [G] | `forjar-agent` (admission check) and the `model_server` provider; lane lists to infra | Not named in the ruling. Q6. |
| `crates/prah-cli` | **Deleted** [G] | Verbs reappear as `forjar agent <verb>` | Not named in the ruling. Q6. |
| `hooks/subagent-lock.sh`, `gh-comply-guard.sh`, `compact-pressure.sh`, and the fourth hook | **Deleted** once replaced | Logic: `forjar agent hook <event>`. Config: infra | Ruling: hook config to infra; glue shell deleted. |
| `skills/prah`, `skills/quorum-review` | **Moves** | infra (private) | Ruling. |
| Other files under `skills/` (the count 83 is files; how many skills: not measured) | **Moves** [G] | infra | |
| `skills/prah/scripts/route.sh` | **Deleted** once replaced | Values: infra routing policy. Logic: `forjar-agent` routing engine | |
| `.../quota.sh` | **Deleted** once replaced | Values: infra quota weights. Logic: `forjar-agent` | |
| `.../model-gate.sh` | **Deleted** once replaced | `forjar-agent` model gate | Ruling names the model gate. |
| `.../phase-boundary.sh` | **Deleted** once replaced [G] | `forjar-agent` if generic, else the skill in infra | Purpose not measured. |
| `models.tsv`, routing values, quota weights, repo and lane lists, hook config | **Moves, first** | infra `fleet/policy/` | Ruling: policy files to infra first. |
| `install.sh` | **Deleted** once replaced | The `harness` resource apply | Ruling. |
| `verify.sh` | **Deleted** once replaced | `forjar agent verify`, same `N/N OK` line | Ruling. |
| Loop and glue shell | **Deleted** once replaced | forjar loops and provider | Ruling. |
| `scripts/` (23, not read) | Per file: engine helper moves as Rust; policy or host data to infra; the rest deleted | | |
| `contracts/` (26) | **Moves beside the code it binds** | Engine contracts to `crates/forjar-agent/contracts/`; skill and policy contracts to infra | Ruling. |
| `tests/` (2,186 files) | Follow their subject | Engine tests ported to forjar (must reach 95% line coverage there); skill tests to infra; tests of deleted shell deleted | |
| `docs/` (405) | RAH-001 spec **moves** to infra (ruling). Engine docs rewritten for forjar's book with fleet detail removed. The rest stays in the archived repo | | |
| Git history | **Not imported into forjar** [G] | Stays in the archived private repo | Protects against secrets and private names in old commits. `VENDORED.md` in the crate records source commit and date, as the two existing vendored crates do [R]. |
| The repository | **Frozen** except fixes now; **archived read-only** after the last host leaves it | | Ruling. |

### 9.2 infra and the lab host

| Item | Fate |
|---|---|
| `fleet-sense.sh`, `pane-scan.sh`, `never-stop.sh`, `cop-restart.sh`, their timers and units | **Deleted**; replaced by loops `sense` and `supervise` |
| Keeper fast-forward timer | **Deleted**; replaced by loop `keeper-ff` |
| `fleet/cop/cops.tsv` | **Generated** by the `roster` resource |
| Token mint scripts with per-App profiles | Profiles **become forjar YAML** (`api_budget`); mint goes behind the wrapper |
| `handoff/<cop>/LANE.md`, `ORDERS.md` | **Stay**, declared and hashed; ORDERS gains a JSONL journal |
| `LOOP-STATE.json` | **Stays**, same schema, written by forjar |
| New in infra | `fleet/policy/`, the two skills, RAH-001 spec, `fleet/hosts/<host>.yaml`, policy contracts |

### 9.3 forjar gains

`crates/forjar-agent` with its contracts; eleven neutral types; tmux, apr and local providers; adapters and fakes (`SessionApi`, `HarnessApi`, `ModelServerApi`, `GitApi`, `ChannelApi`, `RateLimitApi`, `LedgerApi`); `shapes/usf.ttl`; `contracts/usf/`; loop typed tasks; `forjar agent hook|verify|route|receipt`; `forjar local fleet import|replay|diff`; span ingest to SQLite under `db`; `examples/usf-factory/` with invented names.

### 9.4 Shell-file reduction (estimate)

| Where | Today | After | Basis |
|---|---|---|---|
| prah | 303 [B] | 0 live (repo archived) | Ruling. |
| Reborn in infra with the skills | 0 | **Estimate: 60 to 150** | Skills and their tests carry shell; how many of the 303 sit under `skills/` and `tests/` is not measured. Wide range for that reason. |
| Reborn in forjar | 0 | **Estimate: 0 to 5** (gate wrappers only) | Engine arrives as Rust. |
| infra and the lab host timers | Not measured in total | **Estimate: minus 4 scripts, their units, and the per-App mint profiles** | The four named scripts are the measured part. |
| Net across the three repos | 303 plus infra's unmeasured count | **Estimate: 150 to 245 fewer shell files, about 50% to 80% of prah's 303** | Low confidence. The measurement PR replaces this row with a count. |

---

## 10. (f) Migration PRs per repo

Rules for every PR: under 400 changed lines, files under 500 lines, tests with fakes, no Python, provisioning only via forjar or make. forjar PRs also meet 95% line coverage, clippy clean, a quorum receipt, and `make dogfood`. "Now" marks work that does not wait for W and M under decision 4 (confirm in Q1).

### 10.1 infra (private)

| PR | When | Change | Test |
|---|---|---|---|
| I01 | Now | `fleet/policy/`: routing values, quota weights, `models.tsv`, repo and lane lists, hook config, copied from prah at the freeze commit with source hashes | Byte-equal to the prah files; secret scan clean |
| I02 | Now | Skills `prah` and `quorum-review` moved; installed to hosts by forjar `file` resources | Skill tests pass from the new path |
| I03 | Now | RAH-001 spec moved; measurement appendix: the four scripts, LOOP-STATE schema, pane-scan output, ORDERS format, launch command, RAID mount, worker process shape, `verify.sh` output and N, fourth hook, the 23 scripts and 303 shell files with a fate each, R-1 to R-7 texts, account limits, `apr` API and verb outputs. Plus the append-only `loop-state.jsonl` journal as a read-only task | Reviewed against the files; one journal line per tick |
| I04 | After F03 | `fleet/hosts/host-a.yaml`: harness (`engine: prah`), agents, roster. Cutover: `cops.tsv` generated; drift report only | Shadow week: zero diffs between generated and hand file |
| I05 | After F21 to F25 | `quorum`, `token_budget`, `agent_pool`, `model_server`, `log_sink` declarations with measured limits | Stage 1 passes with no placeholder zeros |
| I06 | After F22 | Collector config: file exporter to RAID for agent spans; X-Ray pipeline only for AWS traces; ingest timer | Three spans in, three rows; nothing agent-related forwarded off the LAN |
| I07 | After F27 | Fact file for arbiter rendered; arbiter reads pools and budgets from it; assignment journal turned on | Arbiter decisions unchanged on a replayed day |
| I08 | After F30 | Loops declared in shadow; daily shadow report | Section 8.3 exit rule |
| I09 to I12 | After I08 | Cutovers: `sense` (retires `fleet-sense.sh`, `pane-scan.sh`); `supervise` spawn (`never-stop.sh`); `supervise` restart (`cop-restart.sh`); `keeper-ff` | Per cutover: schema golden; UC-02 at runtime; zero restarts of working agents over 7 days; injected dirty tree raises the andon at 60 min |
| I13 | After F10 | Harness engine switch per host, report-only first, then `engine: forjar-agent`; prah hooks unregistered | Hook verdict parity over the shadow period; `forjar agent verify` N of N |
| I14 | After F20, M10 | API budgets enforced; one role per App | Keeper pause count zero over 7 days |
| I15 | After F23, F26 | Token budgets enforced; local fallback on | UC-09 and UC-12 green for 7 days |
| I16 | After I09 to I13 plus 7 days each | Delete the four scripts, units, their tests | None referenced by any unit |
| I17 | After I06 | Dashboard, local WASM | Views render from a recorded day |

### 10.2 prah (prah)

| PR | When | Change | Test |
|---|---|---|---|
| P01 | Now | Freeze: README and CODEOWNERS notice, fixes only; policy read from the infra path with the in-repo copies removed | prah tests pass reading infra policy; `verify.sh` still N of N |
| P02 | Now | Tag the freeze commit; record it as the port source | Tag resolves; hashes recorded in I01 |
| P03 | After I13 on every host plus 14 days [G] | Final pointer commit; archive read-only | No host unit or settings file references the repo |

### 10.3 forjar (public)

| PR | When | Change | Depends on | Test |
|---|---|---|---|---|
| F01 | Now | Spec `docs/specifications/FJ-USF-001.md`; split `resource.rs`; eleven `ResourceType` variants declaration-only, following the `AmiBake` precedent but with their own error text | none | No existing desired-state hash moves; declaring one and applying fails with a message naming the type |
| F02 | Now | Spec structs and `spec_of` for `harness`, `agent`, `roster` | F01 | One bad declaration per rule |
| F03 | Now | Spec structs for `quorum`, `agent_pool`, `token_budget`, `model_server`, `loop`, `checkout`, `order_channel`, `api_budget` (two PRs if over 400 lines) | F01 | Same |
| F04 | After F02 | `crates/forjar-agent` skeleton: workspace member, `VENDORED.md`, licence field, secret-scan and name-scrub test over the crate tree; slot lock ported | F02, P02 | Property tests; UC-06 slot bound; scrub test fails on a planted private name |
| F05 | After F04 | Model gate ported | F04 | Table tests from policy fixtures with invented names |
| F06 | After F04 | Quorum receipt predicate; replaces the shell logic in `quorum-store-gate.sh`; UC-08 | F04 | Existing `test-gate-e-store.sh`, `test-gate-r-store.sh` pass unchanged; every single-field corruption fails |
| F07 | After F06 | Receipt lint and `Pmat-Ticket` trailer lint (prah-lint) | F06 | Fixtures from forjar's own `.quorum/` receipts |
| F08 | After F04 | `forjar agent hook <event>`: slot-lock, gh-guard, compact-pressure, fourth hook; report-only flag; startup time measured and recorded | F04 to F05 | Golden verdicts recorded from the prah hooks on the same inputs |
| F09 | After F08 | `forjar agent verify`, strict `N/N OK`; `HarnessApi` and fake | F08 | `3/4 OK`, timeout, missing registration each classified |
| F10 | After F09 | Harness provider on tmux: hook registration per account, policy pins, allowlist render; replaces `install.sh` | F09, W03 or a direct handler [G] | Second apply zero writes; UC-06 under failure injection |
| F11 | After W02 | `SessionApi`, fake, `TmuxCli` read side | W02 | Failed read is `Err` |
| F12 | After F11 | Agent `state-query` and drift: socket, model, account, cwd, lane, harness version | F11, F09 | Wrong socket, wrong model, old harness, unreadable pane classified |
| F13 | After F02 | `roster` generator and TSV parser; `make roster` | F02 | Round-trip; byte-equal golden |
| F14 | After W12 | RDF mapping and shapes U01 to U04, U09 | W10, W11, W12 | One bad fixture per shape |
| F15 | After F12 | Health assertions: idle classifier, output rate; verdict-compatible with `pane-scan.sh` | F12, I03 | Recorded pane captures per class |
| F16 | After F03 | `checkout` adapter via `gitenv`; first-seen-dirty stamp; shape U06 | F03, W11 | Temp-repo: clean, dirty, behind, diverged |
| F17 | After F16 | `checkout_ff`, deploy guard; UC-04 | F16, W18 | Property tests at every interleaving |
| F18 | After F17 | Live-edit capture with secret lint, branch, PR | F17, M02 | One PR per dirty interval; lint failure blocks the push |
| F19 | After F03 | `order_channel`: journal, importer, ack, prefix hash, pane delivery; shape U07; UC-03 | F03, F11 | Duplicate delivery has one effect |
| F20 | After W05 | `api_budget`: `RateLimitApi`, fake, wrapper counters; shape U08; UC-05 | F03, W05 | Keeper floor never crossed under generated load |
| F21 | After F06 | `quorum` resource: allowlist render, merge-queue entry config, drift; shapes U10, U11 | F06, F14, M03 | Allowlist equals lanes; unsatisfiable routing rejected |
| F22 | After W20 | GenAI turn span schema; emit from the turn hook; `LedgerApi`; span ingest to SQLite under `db`; shape U15 | F08, W20 | Duplicate, late, out-of-order spans leave totals unchanged |
| F23 | After F22 | `token_budget`: windows, shares, floor action, fact-file render; shape U13; UC-12 | F22 | Conservation against an independent total; gap above tolerance is UNMEASURED |
| F24 | After F03 | `model_server` on `apr`: unit render, health, bench floor, VRAM, weights checksum; `ModelServerApi` and fake; shape U14 | F03, I03 measurements | Fake server below the floor is unhealthy; changed weights detected |
| F25 | After F24 | Local-lane admission check (prah-lanes port): probe, admit, parity receipt bound to the checksum; UC-10 | F24, F04 | Every way of invalidating the receipt removes the lane |
| F26 | After F23, F05 | Routing and budget engine as a pure function (route and quota logic), with fallback to local; UC-09 | F23, F25 | Property test over generated queues, budgets, policy tables |
| F27 | After F03 | `agent_pool`: limits render, launch template, assignment-journal reader and monitor; shape U12; UC-11 | F03, W16 | Model scheduler with duplicates and crash-restart; overlapping lease detected |
| F28 | After W18 | Neutral `loop`: expansion, typed tasks, `loop_mode`, timer render; shape U05; UC-07 | W13, W18 | Expansion golden; shadow issues zero writes |
| F29 | After F28 | `supervise` decide function, pure; UC-01, UC-02 | F28, F15 | Property tests; Kani on lease and cooldown |
| F30 | After F29 | `agent_spawn`, `agent_restart` on tmux with the measured launch command | F29, F11 | Second apply spawns nothing; restart lands on the declared socket |
| F31 | After F28 | `forjar local fleet import|replay|diff`; 2-3 Dec fixture | F28, I03 | The five findings at the expected ticks |
| F32 | After W23 | Stage 6 and 7 wiring: canaries, monitors for the UC set, scoped andon | W23, F29 | Broken candidates not promoted; violating day trips each andon |
| F33 | After F21, M05 | Merge queue entry calls the predicate; gate E calls it from the previous release; C-25 | F21, M05 | PR without receipt or trailer never enters on the model GitHub |
| F34 | After F32 | `examples/usf-factory/` with invented names; book chapter | F32 | Fresh checkout passes stages 1 to 3; scrub test clean |

Counts: infra 17, prah 3, forjar 34 listed. F04 to F09 and F25 to F26 port 108 Rust files [B] whose sizes are not measured; under the 400-line rule each of those rows is a series, so the real forjar count is higher and **not measured**. Elapsed time: not measured.

Sequence that honours "start now": I01, I02, I03, P01, P02, F01, F02, F03 this week; F04 to F09 as soon as F02 merges; everything touching the neutral layer, RDF, the runner or the merge queue waits for its W or M dependency.

---

## 11. (g) Toyota Way mapping

| Principle | Mechanism |
|---|---|
| Jidoka | Seven stages on the factory itself; UNMEASURED blocks action, lane use and fallback; restart only on a fresh, classified observation (UC-02); verify must be exactly N of N (UC-06); a quorum with a corrupted or voided receipt stops the PR (UC-08) |
| Andon | Scoped kill-switch per harness, agent, pool, budget, model server, checkout or channel. Triggers: dirty checkout at 60 min, unacked order, API or token floor, missed tick, verify not OK, overlapping lease, ledger gap above tolerance, server below the bench floor |
| Poka-yoke | Roster and allowlist generated from one declaration; socket `default` unrepresentable (U02); one restarter (U03) and one scheduler (U12) by construction; routing that makes quorum impossible is rejected before it runs (U11); a token budget cannot be declared as zero (U13); a local lane cannot be declared without admission (U10, U14); shadow mode cannot act (UC-07) |
| Standard work | One per-host YAML; one launch path; one restart path; one receipt predicate; one engine version per host; policy as data files; lane files as each agent's work sheet |
| Genchi genbutsu | Model, tokens and cost read from each turn's span; harness read by verify; drift from tmux, `/proc`, git, the rate-limit API, the server and the ledger; a real day replayed and a real week shadowed before any timer or hook is removed |
| Kaizen | Each measured incident of 2-3 Dec is a shape or contract with a falsifier; each new one adds one |
| Heijunka | Token budgets with shares level spend across the window; pools with min and max level worker load; local fallback absorbs peaks; per-tick restart cap and cooldown |
| Just in time | arbiter pulls from per-PR queues against remaining budget; workers exist only while they hold a work item |
| Muda | Duplicate timers and watcher-watchers removed [Mem]; two receipt checkers become one; hand-kept TSV and allowlist go; cheap work moves to local models; tokens spent with no output become visible per cop |
| Hansei | Nightly replay diff; shadow report; cost per merged PR per model on the dashboard |
| Respect for people | [Mem] The owner signs nothing: andons are raised and cleared by supervisor and controller-agent with a log; he gets a dashboard and questions, not approvals |

---

## 12. (h) Top risks

1. **The harness becomes public.** Four exposures. (a) Leak: secrets, account names, host names, private repo names and internal URLs in ported code, tests, fixtures and comments. Mitigations: no git history import; policy and skills stay private; a scrub test in the crate that fails on a list of private names and on token patterns; a human review per port PR; `VENDORED.md` for provenance. (b) Gate mechanics are readable by anyone, including by the agents being gated: a receipt is a file an agent can write. The quorum must not rest on obscurity: verdicts bound to head SHA, posted by distinct identities, timestamps checked, and UC-08 run where the author cannot edit the inputs. (c) Supply chain: the fleet's hooks become a public crate that accepts outside PRs. Hosts pin a released version and promote through canary; CODEOWNERS on `crates/forjar-agent`. (d) Licence and provenance: forjar is `MIT OR Apache-2.0` [R] while the ruling says Apache-2.0; prah's own licence and any third-party code inside it are not measured.
2. **forjar's gates on ported code.** 108 Rust files and 2,186 test files of unmeasured size must meet 95% coverage, the 500-line rule, TDG and complexity limits, quorum receipts and dogfood. The port could take far more PRs than listed.
3. **The forjar binary becomes the in-session hook runtime.** It runs on every Bash call. Startup time is not measured; a slow hook taxes every agent turn, and a forjar bug or a missing binary breaks every session at once. Needs a measured latency budget, a small hook entry path, and a ruling on fail-closed against fail-open (Q8).
4. **Self-hosting loop.** forjar's PRs are gated by forjar-agent, written by agents running under forjar-agent, supervised by forjar loops. A bad release can block its own fix. Mitigations: gate with the previous release; hosts pin; a documented manual path through controller-agent.
5. **Two start rules.** "Build waits for W and M" and "start now in parallel" conflict for the engine port. Rev 2 lands types declaration-only and the crate standalone. If Q1 goes the other way, F04 to F09 move behind W.
6. **Local model quality.** The only server measured is a 0.6B model. Its value as a reviewer or coder is not measured; a weak third lane makes the quorum two lanes in practice while still passing UC-08. Parity is the only gate and its content is not measured.
7. **`apr` unknowns.** OpenAI-compatible API not measured; whether `apr code` uses a running server; VRAM sharing; token counts in responses. `model_server` and `ModelServerApi` are provisional until I03 measures them.
8. **Token limits are unmeasured**, and may not be readable from the provider for subscription accounts. Without a real limit, budgets enforce only a self-imposed number, and "conserves within tolerance" has only the transcript as its independent total.
9. **Telemetry gaps.** Per-turn token data from Claude Code and the cached-token attribute name are to verify. A collector or ingest outage blinds the budget; the design treats that as UNMEASURED and stops new assignments on that budget, which is itself an outage risk against [Mem] "the system must never wait".
10. **Scheduler boundary.** arbiter assigns; forjar supervises. If arbiter also restarts or nudges, or `supervise` also assigns, two actors touch one agent and UC-02 or UC-11 breaks. arbiter was not read. Q4.
11. **prah and arbiter were not read.** The `harness` fields, the port mapping, the fact file and the assignment journal are fits to the brief.
12. **Effective-model read-back** now rests on turn spans, which do not exist yet; until F22 it falls back to unverified transcript fields.
13. **No recorded history may exist** for replay and shadow until I03.
14. **Idle classification by pane scraping is fragile**, and restarts lose context; whether today's restart resumes or starts fresh is not measured.
15. **Receipt form and the N22 collision** leave C-25 without one agreed input until Q3 and Q5 are answered.
16. **Live-edit capture can publish secrets or half-edits**; the existing secret lint's fit is not measured.
17. **API budget enforcement is cooperative**; GitHub secondary limits are not modelled.
18. **Derived facts.** About 35 derived predicates sit in planner code the shapes cannot see; each needs its own property test.
19. **Scope.** 54 listed PRs plus the port series, on top of W and M, sharing W10 to W13, W18, W20, W22, W23. Gemini's over-scope finding on FJ-SERVERLESS-001 applies with more force here.
20. **Kubernetes rendering is a sketch**; no cluster exists.

---

## 13. Open questions for the owner

| # | Question | Recommendation |
|---|---|---|
| Q1 | "Start now" (06:48) against "build waits for W and M" (06:39): does the engine port and the declaration-only types start now, with only runner, RDF and merge-queue work waiting? | Yes. |
| Q2 | Licence of `forjar-agent`: Apache-2.0 only, or the workspace's `MIT OR Apache-2.0`? And what licence does prah carry today? | Follow the workspace unless you want patent terms only; confirm prah's licence before the first port PR. |
| Q3 | `N22` is used twice in FJ-SERVERLESS-001. Renumber the receipt entry shape to N23? | Yes. |
| Q4 | Idle cop with work available: arbiter assigns and forjar never nudges, or forjar keeps a nudge step? | arbiter assigns; forjar restarts only dead or misconfigured sessions. |
| Q5 | Merge queue reads which receipt: the store form with a model per lane, or `.quorum/<branch>.json`? | Store form as the predicate input; branch file as evidence. |
| Q6 | prah-lanes and prah-cli are not named in the ruling. Lanes engine into `forjar-agent` and CLI verbs into `forjar agent`? | Yes to both. |
| Q7 | May a 0.6B local model be a counted quorum lane today, or only after a larger model passes parity? What parity mark admits a lane? | Cheap work now; lane and fallback only for a model that passes a parity mark you set. |
| Q8 | Hook failure mode when the forjar binary errors or times out: block the action (closed) or let it through (open)? | Closed for the `gh` guard and slot lock; open with an andon for compaction pressure. |
| Q9 | Token budgets: the real limit and window per account, shares per role, and the action at the floor (throttle, route to local, andon)? | Measure first; route to local for cheap classes, throttle the rest, andon for P0. |
| Q10 | arbiter has factory comply and score [Mem]. Does arbiter call `forjar validate/drift --shapes` and store rows? | Yes; one rule set. |
| Q11 | Liveness N per class of agent and what counts as output? | P0 repo cops 30 min, others 60, controller 15; commit, PR, review, merge, receipt, ack. |
| Q12 | Restart age and cap before retire? | Restart at 15 min idle-dead; retire and escalate after 2 in 24 h. |
| Q13 | App roles with the new merge-only App: keeper, agents, webhook, merge? Floors? | That split; keeper floor 20% until M10 measures use. |
| Q14 | Live edits: auto-open the PR at 30 min after a secret lint, or andon only at 60 min? | Auto-open at 30; andon at 60 either way. |
| Q15 | Operator sessions declared as `operator` and exempt? | Yes. |
| Q16 | Is importing prah's git history into public forjar ruled out? | Yes; fresh copy with a provenance file. |

---

## 15. Gemini hostile review (3 Dec 2026)

Input: sections 0, 1, 4 and 9 to 13 (44 KB; the full 98 KB text was refused by the panel). Verdict: **FAIL**.

| # | Defect | Gemini's fix | Disposition |
|---|---|---|---|
| G1 | Scope: 54+ PRs across repos | Defer neutral types, local model pools and RDF shapes; port the prah engine first | Open: owner ruling on scope cut |
| G2 | Public harness lets agents read and evade checks | Verify receipts where agents cannot edit the inputs | Agrees with risk 1(b); make UC-08 run off-host a precondition of F04 |
| G3 | forjar on every Bash call can freeze sessions | Small shim with a strict timeout | Agrees with risk 3; add a measured latency budget before F-hook PRs |
| G4 | 0.6B local model quality unmeasured | No counted lane until parity passes | Matches Q7 recommendation |
| G5 | "Start now" against "wait for W and M" | Decouple crate creation from W and M | Matches Q1 recommendation |
| G6 | Collector outage halts assignment | Fall back to local file logging, do not block | Change: telemetry outage degrades to file spool, not UNMEASURED-stop |
| G7 | Two receipt checkers; N22 reused | One Rust predicate in forjar-agent; renumber to N23 | Matches Q3 and Q5 |
| G8 | Budgets rest on unbuilt spans | Count at a proxy wrapper until spans exist | Open: measure whether a proxy is possible for subscription accounts |

Gemini's answers to Q1 to Q16 agree with every recommendation in section 13; on Q7 it is stricter (no 0.6B lane at all before parity).

## 16. Owner rulings (3 Dec 2026)

| Question | Ruling |
|---|---|
| Scope (G1) | Phase 1 is the engine port: `forjar-agent` crate, prah retirement, quorum predicate. `token_budget`, `model_server` and RDF shapes are deferred to phase 2. |
| Q1 start | Start the engine port now; runner, RDF and merge-queue work still wait for W and M. |
| Q2 licence | `forjar-agent` is `MIT OR Apache-2.0`, matching the workspace. prah's own licence is checked before the first port PR. |
| Relicence | prah code (today UNLICENSED) is relicensed MIT OR Apache-2.0 by its owner for the forjar-agent port (07:24 Madrid). |
| Q7 local lane | The local model does cheap work only. No counted quorum lane until a model passes a parity mark. |

Q3 to Q6 and Q8 to Q16 take the section 13 recommendation unless ruled otherwise (Gemini concurred with each).

### 16.1 Arbiter rulings (3 Dec 2026, 07:27 Madrid)

These supersede the section 1 and section 4 text that keeps arbiter as a separate repo.

| Question | Ruling |
|---|---|
| Where arbiter lives | The engine moves into forjar; infra keeps only the configuration (roster, priorities, trust policy). |
| Shape | Own workspace crate `forjar-arbiter`, run as its own daemon pinned to the previous release. |
| Timing | Design and build now, in parallel with the prah port and W and M. |
| Trust and ledger code | Public in forjar. Checks must hold in the open: bound to head SHA, distinct identities, inputs the author cannot edit. |
| Product | forjar is a control plane with a scheduler, by decision. |

Owed as rev 3: an arbiter fate table with measured line counts and the arbiter licence (not measured here; the arbiter repo was not read).

### 16.2 Remaining rulings (3 Dec 2026, 07:38 Madrid)

| Question | Ruling |
|---|---|
| Q3 to Q6, Q9 to Q16 | The section 13 recommendation is adopted for each. |
| Q8 hook failure | Fail closed for the `gh` guard and the slot lock; fail open with an andon for compaction pressure. |
| Review of spec PRs | The non-author PASS is a Fable 5.2 review that reads the whole file plus a Gemini PASS receipt. |
| Merge of this spec | Not before rev 3 (scope cut, Gemini fixes G1 to G8, arbiter fate table) passes Gemini on the whole text. |

### 16.3 Rulings after the adversarial review (3 Dec 2026, 07:48 Madrid)

| Question | Ruling |
|---|---|
| Fleet names in the public repo | Fleet-specific material (real per-host YAML, host, agent, repo and App names, the arbiter fate table) lives in the private config repo. This file uses invented names. The branch history was rewritten. |
| Phase 1 | The `forjar-agent` engine crate plus one receipt predicate. prah stays live until phase 2 replaces its routing and quota. This narrows "prah retirement" in section 16. |
| Arbiter port scope | All arbiter crates move to forjar, as ruled in 16.1: 122,626 lines measured, at least 307 PRs at the 400-line rule, 87 Rust files over forjar's 500-line limit to split. |
| Trust mechanism | Each review lane signs its verdict with a key the author cannot hold. A verifier off the agent host checks the signatures before merge. It is built before any port PR merges. |

### 16.4 Rulings on review blockers D03, D08, D09 (3 Dec 2026, 07:58 Madrid)

| Question | Ruling |
|---|---|
| Verifier location (D03) | A second lab box the agents cannot log in to, provisioned by forjar, now. It moves to the serverless platform when the W work lands. |
| Break glass (D09) | The owner alone, with a static shell shim on the host: no forjar binary, no agent session. Every use raises an andon and is logged. |
| Review lanes (D08) | Three non-author lanes: Fable 5.2, Gemini, and a Sonnet agent. One PR adds Fable 5.2 to `scripts/quorum-models.json`, judged by the base gate. |
| Rev 3 author | A fresh Fable 5.2 planning agent, from the adversarial review and these rulings. |

## 17. Adversarial review (Fable 5.2, 3 Dec 2026)

Coverage: every line of this file at head `a57aafd`, all 339 rows of the arbiter fate table, 22 [R] claims (17 confirmed, 3 refuted, 2 stale or partial). Verdict: **FAIL**, 48 defects, 10 blockers. The reviewer shares a model with the commits that added 16.1 and 16.2, so by forjar's store-gate rule it does not count as a non-author lane.

| ID | Blocker | State |
|---|---|---|
| D01 | The rev 3 branch dropped 16.2 and applied no Gemini fix | Open: rev 3 is rebuilt on this file |
| D02 | Phase 1 was not separable from deferred work | Ruled in 16.3; sections 9 and 10 still to rewrite |
| D03 | Off-host receipt check required before F04, but no PR builds it | Ruled in 16.3; PR to add |
| D04 | "Distinct identities" had no mechanism; shape U08 forbids it | Ruled in 16.3 (lane keys); U08 to amend |
| D05 | Receipts are unsigned files; forgeable and replayable | Ruled in 16.3; store location and writer to specify |
| D06 | Arbiter port unsized and absent from section 10 | Sized in 16.3; section 10.4 to add |
| D07 | A private-name scrub cannot live in a public crate | Open: name scrub runs on the private side; public CI checks token patterns only |
| D08 | Fable plus Gemini is two lanes; the gate needs three allowlisted non-author models | Open |
| D09 | Fail-closed hooks in one binary can stop every session; the escape is itself gated | Open: a break-glass path with no forjar binary and no agent session |
| D10 | Fate table sorted by string match, not by function | Superseded by "move everything" in 16.3; splitting and fixtures still to size |

Refuted [R] claims, to correct in rev 3: 188 `.quorum` receipts, not 189; `quorum-gate.sh` is 823 lines, not 767; `log_sink` is not an existing type. Stale: the N22 collision is already fixed on main (N22 and N23), so Q3 is closed.

Merge condition (16.2) stands: this file does not merge until rev 3 applies D01 to D10, the 38 major and minor defects, and Gemini G1 to G8 in the body text, and passes review on the whole text.
