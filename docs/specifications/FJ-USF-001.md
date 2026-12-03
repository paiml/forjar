# FJ-USF-001 (plan, rev 3): the Unified Software Factory as forjar resources

Status: design plan, revision 3, 3 Dec 2026. Supersedes rev 2 in full. The body is rewritten to the owner's rulings. Plan only.

Layout: Part 1 is sections 0 to 6 (rulings, facts, architecture, trust, failure modes, arbiter port, example). Part 2 is sections 7 to 18. Each part is under 45 KB so a review panel can take it whole; the boundary is the line `<!-- PART 2 -->`.

| Tag | Meaning |
|---|---|
| [R] | Read in this session, with file and line: the forjar checkout at `0c53b2f` (branch `docs/fj-usf-001`), or FJ-SERVERLESS-001 ("the companion") at `origin/main` `e7769ea` |
| [B] | From the brief: rev 2, the adversarial review (D01 to D48), the Gemini review (G1 to G8), the arbiter measurement totals. Not re-measured here |
| [G] | My proposal. Needs a ruling or a measurement |
| not measured | Nobody has read it |
| to verify | General knowledge of a third-party tool (Claude Code, GitHub, OpenSSH, tmux) |

Not read: prah, arbiter source, the private config repo, any lab host, `scripts/quorum-gate.sh` beyond its line count, `scripts/dogfood/lib/receipt.sh` after line 80, every workflow except `quorum.yml`.

Names: every host, agent, repo, App and path in this file is invented (`host-a` the agent host, `host-b` the verifier box, `controller-agent`, `repo-agent-a`, `supervisor`, `example/infra` the private config repo, `example/repo-a`, `example-agents`). No mapping to real names is kept in this repo. `prah` is the real name of the ported engine and is public by ruling (B22).

---

## 0. Binding rulings (one table; merges rev 2 sections 0.1, 16 to 16.4, and the rulings of 18.1)

Later rulings narrow earlier ones. The "In force" column is the only text that binds.

| Id | Topic | In force | From | Narrows or replaces |
|---|---|---|---|---|
| B01 | Loops | forjar declares and checks the harness. forjar's workflow runner runs the supervision loops and replaces the four timer scripts. Cutover by shadow run: both decide, only the old acts, decisions are compared, then timers go | 0.1 #2 | |
| B02 | Merge entry | A PR enters the merge queue only with the three-lane receipt and a `Pmat-Ticket:` trailer (companion 18, C-25) | 0.1 #3 | |
| B03 | Start | The engine port starts now. Runner, RDF and merge-queue work wait for W and M | 16 | "build waits for W and M" |
| B04 | Phase 1 | The `forjar-agent` engine crate plus one receipt predicate. prah stays live until phase 2 replaces its routing and quota | 16.3 | "prah retirement" in 0.1 #4 and 16 |
| B05 | Deferred | `token_budget`, `model_server` and RDF shapes are phase 2 | 16 | |
| B06 | prah end state | Generic engine to public `forjar-agent`. Fleet policy, the two skills and the harness spec to the private config repo. Glue shell deleted once replaced. No secrets in forjar. No git history import | 0.1 #4, 16.2 | |
| B07 | Licence | `forjar-agent` is `MIT OR Apache-2.0`. prah, unlicensed today, is relicensed by its owner for the port | 16 | |
| B08 | Local models | Cheap work only: summaries, triage, log digests. Never a counted quorum lane until a model passes a parity mark the owner sets | 16 | 0.1 #5: no local lane, no quota fallback. Local coding workers are removed until parity (Q2) |
| B09 | Scheduler | The arbiter engine is the single scheduler. It lives in forjar as crate(s) `forjar-arbiter` and runs as its own daemon pinned to the newest patch of the previous minor line (Q3). The private repo keeps configuration only (roster, priorities, trust policy). forjar is a control plane with a scheduler | 0.1 #7, 16.1 | rev 2 sections 1 and 4 (arbiter as a separate repo) |
| B10 | Arbiter scope | Move everything: all arbiter crates. 122,626 lines, at least 307 PRs at 400 lines, 87 Rust files over 500 lines to split. Track A alone may use verified-move PRs up to 1,500 lines (Q6). Design and build now, in parallel with the prah port and W and M | 16.1, 16.3 | the string-match fate rule |
| B11 | Trust | Each review lane signs its verdict with a key the author cannot hold. The checks hold in the open: bound to head SHA, distinct identities, inputs the author cannot edit | 16.1, 16.3 | |
| B12 | Verifier | Off the agent host: `host-b`, a locked cloud instance with no login path, provisioned by forjar. Review lanes run on it, each with its own uid, its own managed sign-only key and a model API credential the owner places in the secret store (Q4). Built before any port PR merges. Moves to the serverless platform when W lands | 16.3, 16.4, 18.1 | "a second lab box" in 16.3 and 16.4 |
| B13 | Hook failure | Fail closed for the `gh` guard and the slot lock. Fail open with an andon for compaction pressure | 16.2 | |
| B14 | Break glass | The owner alone, with a static shell shim on the host. No forjar binary, no agent session. Every use raises an andon and is logged | 16.4 | |
| B15 | Review lanes | Code PRs: three non-author lanes from Fable 5.2, Gemini, a Sonnet agent. Spec-only PRs: Gemini, a Sonnet agent and an Opus agent count; Fable 5.2 is an uncounted fourth read (Q1). One PR adds Fable 5.2 to `scripts/quorum-models.json`, judged by the base gate | 16.4 | "Fable plus Gemini" in 16.2 |
| B16 | Spec merge | Not before rev 3 passes review on the whole text | 16.2 | |
| B17 | Telemetry | One OTel span per agent turn, GenAI conventions, lab collector, SQLite beside the render DB, an owner dashboard. X-Ray only for AWS traces. Phase 2 by B05 | 0.1 #6 | |
| B18 | Types | New resources `quorum`, `agent_pool`, `token_budget`, `model_server`, with contracts for quorum independence, routing within budget, local lane after admission, assign once, token conservation. Timing per B04 and B05 | 0.1 #8 | |
| B19 | Hygiene | Fleet material (real YAML; host, agent, repo and App names; the per-file arbiter table) lives in the private config repo. This file uses invented names | 16.3 | |
| B20 | Adopted answers | Idle agent with work: the scheduler assigns; forjar never nudges and restarts only dead or misconfigured sessions. The store form is the predicate input; the branch file is evidence. Lanes engine to `forjar-agent`; CLI verbs to `forjar agent`. Budgets: measure first. The scheduler calls `forjar validate` and `drift`; one rule set. Liveness: P0 30 min, others 60, controller 15. Restart at 15 min idle-dead; retire after 2 in 24 h. App roles keeper, agents, webhook, merge; keeper floor 20%. Live edit: auto-PR at 30 min after a secret lint, andon at 60. Operator sessions exempt | 16.2 | rev 2 Q4 to Q6, Q9 to Q16 |
| B21 | Rev 3 author | A fresh Fable 5.2 planning agent | 16.4 | resolved by B15 (Q1) |
| B22 | Later answers | An andon covering every agent clears itself from `host-b` after two clean ticks; break-glass andons only the owner clears (Q5). Shell and Rust judges both run, ANDed (Q7). The companion is scrubbed in text only (Q8). Verifier v0 checks signatures with OpenSSH (Q9). `prah` is a public name | 18.1 | |

Closed without a ruling: rev 2 Q3 (the `N22` collision). The companion already has N22 and N23 [R: companion lines 503, 507].

---

## 1. Facts

### 1.1 forjar [R]

| Fact | Where | Consequence |
|---|---|---|
| Licence `MIT OR Apache-2.0`, version 1.34.3, MSRV 1.89, members `crates/*` and `.` | `Cargo.toml` 3, 5, 21, 25 | A new directory under `crates/` is a workspace member at once; every workspace gate applies to it |
| Two vendored crates, each with a `VENDORED.md` that names the upstream source commit | `crates/forjar-contracts/VENDORED.md` 5-7 | Precedent. For a private source the public file must not carry the private hash (3.8) |
| `ResourceType` has 26 variants. None is `agent`, `harness`, `quorum` or `log_sink`. `User`, `File`, `Service`, `Task`, `GithubRelease` exist | `src/core/types/resource_enums.rs` 15-71 | `host-b` can be provisioned now with existing types. `log_sink` is planned (companion W01, line 738), not existing |
| `AmiBake` is "declaration only in slice 1" | same file, 67-68 | Precedent for declaration-only types, used in phase 2 only |
| `src/core/types/resource.rs` is exactly 500 lines | `wc -l` | The first phase 2 PR that adds a spec field splits it |
| The store receipt is out of tree, keyed by repo, PR and head SHA, because a committed receipt moves the head | `scripts/quorum-store-gate.sh` 4-8 | Rev 2's in-tree store path was wrong (D05) |
| The author is derived from `Co-Authored-By` trailers on every non-merge commit, never from the receipt | same, 14-20, 67-101 | UC-08 must keep this |
| Raw-text rules: ASCII only, waiver scan, one JSON document, no duplicate keys, exact keys per verdict | same, 21-28, 109-137 | UC-08 must keep these |
| PASS needs at least 3 qualifying lanes over 3 distinct allowlisted models, none a commit author's | same, 27-28, 159-166 | |
| The gate names its own residual: trailers and receipt contents are written by the author, so spoofing "needs a harness-stamped attestation" | same, 39-41 | Section 3 supplies it: lane signatures |
| Gate E runs the unchanged store gate and allowlist read from `MERGE^1`, added to the committed-file checks, never instead of them | `scripts/dogfood/lib/store.sh` 2-4, 13-15, 48-49 | Base-judging stays (3.6) |
| Gate E floors on the committed receipt: lanes, judges and refuters per claim each at least 3; at least one refuted claim or a verified canary block; at least one evidence file; no waiver or override key at any depth | `scripts/dogfood/lib/receipt.sh` 31-51 | UC-08 is ANDed with these |
| The CI job that ran the store gate was taken off `pull_request` on 10 Nov: the runner could not read the store, which sits on the agent host | `.github/workflows/quorum.yml` 10-18 | No job on a PR enforces the store receipt today. The verifier (3.5) closes this |
| `scripts/quorum-models.json`: 8 model ids, 8 author names, none for Fable 5.2 | file, 22 lines | PR V01 |
| `scripts/quorum-gate.sh` is 823 lines. `.quorum/` holds 188 receipts | `wc -l`, `ls` | Rev 2 said 767 and 189 |
| `test-gate-e-store.sh` and `test-gate-r-store.sh` are under `scripts/dogfood/`; the first is "Cargo-less" | file, line 2 | They stay as they are |
| No Ed25519 or SSH-signature crate. `rusqlite` is optional under `db` | `Cargo.toml` 111, 124, 216 | Signature checking needs a dependency decision (3.3) |
| Companion: tracing has no `traceparent` until W20 | companion 759 | "Shared trace ids" is not true today |
| `PMAT-838` (forjar watchdog) is cancelled | `docs/roadmaps/roadmap.yaml` 5472-5480 | Reversed by B01 and B09; the spec PR records it |
| Gates: source files under 500 lines, 95% line coverage, never lower a floor, UNMEASURED is FAIL | `CLAUDE.md` | Applies to every crate added here |

### 1.2 From the brief [B]

| Topic | Fact |
|---|---|
| Fleet | About 26 agent sessions in tmux on one lab host. A hand-kept roster TSV. One lane file per agent. Four timer scripts supervise. A loop-state file every 5 min (schema and history: not measured). Orders are appended to a Markdown file and typed into the pane |
| prah | v1.8.5. Five crates, 108 Rust files (sizes not measured), 303 shell files. Hooks: slot lock (SessionStart, SubagentStart, SubagentStop), `gh` guard (Bash), compaction pressure (event not measured), a fourth hook (not measured). `verify.sh` prints `verify: N/N OK` (N not measured). Routing rules R-1 to R-7 (text not measured). Third-party code inside it: not measured |
| Local model | `apr serve run` runs a 0.6B model on one port. API shape, token counts and review quality: not measured |
| Incidents, 2-3 Dec | Sessions on the default tmux socket never restarted. An agent on a smaller model than the roster said. A deploy checkout dirty for 12 hours. A deploy that overwrote live edits. One GitHub App exhausted |

### 1.3 Arbiter, measured totals [B]

Measured 3 Dec with `wc -l` on the private tree: 1,133 files, 136,200 lines, 339 table rows. The per-file table is private (B19). Licence: `MIT OR Apache-2.0` already [B].

| Slice | Rust files | Lines | Files over 500 lines | PRs at 400 lines (per file, rounded up) |
|---|---:|---:|---:|---:|
| Daemon and CLI crate | 223 | 104,738 | 78 | 386 |
| Decision core crate | 18 | 6,850 | 6 | 26 |
| Batch crate | 27 | 3,732 | 2 | 29 |
| Metrics crate | 1 | 182 | 0 | 1 |
| Monitor web crate | 4 | 932 | 1 | 5 |
| **All Rust** | **273** | **116,434** | **87 (76,838 lines)** | **447** |
| Non-Rust that moves (manifests, verb files, web end-to-end tests, small fixtures) | | 6,192 | | 16 |
| **Moves** | | **122,626** | | **at least 307 by lines; 463 by files** |
| Stays private (fleet fixtures, policy, golden) | | 13,574 | | 0 |

Of the 273 Rust files, 91 are test files (35,817 lines). 64 of those (30,524 lines) match the private-name pattern and need neutral fixtures. That count is an upper bound: the pattern also matches generic words [B]. Arbiter's line coverage today: not measured.

---

## 2. Architecture

### 2.1 Repos

| Repo | Holds | Must never hold |
|---|---|---|
| forjar (public) | `crates/forjar-agent` (slot lock, model gate, receipt predicate, lints, hook shim, verify). `crates/forjar-arbiter*` (the scheduler). The journal auditor in the main crate. Neutral types, shapes and contracts (phase 2). One example with invented names | Secrets, private names, real rosters, routing values, private commit hashes, the private-name list |
| `example/infra` (private) | Fleet policy, the two skills, the harness spec, per-host YAML, scheduler configuration, lane keys' provisioning, the per-file arbiter table, private fixtures, the name scrub and its list, a staging mirror of forjar | Engine code |
| prah (private) | Live and frozen to fixes until phase 2 ends (12.4) | New features |

### 2.2 Who does what

| Concern | Owner | Notes |
|---|---|---|
| Assigning work to an agent or pool | `forjar-arbiter` daemon on `host-a`, release N-1 | The only assigner (B09). forjar's CLI at release N renders the fact file it reads |
| Checking the scheduler | The journal auditor on `host-b` (5.7) | Different host, uid, release and code path from the daemon |
| Supervision: session exists, socket, model, account, harness version | forjar loops `sense` and `supervise` (phase 2; the timer scripts until then) | Restart only dead or misconfigured sessions (B20) |
| In-session gates | `forjar-hook` shim from `forjar-agent` (prah hooks until phase 2) | Per-hook failure mode (4.1) |
| Review | Lane runners on `host-b`, one uid and one key per lane | The author's session requests a review; it does not run the lanes (3.2) |
| Merge permission | The verifier on `host-b` posts one required check | Agents cannot write that check (3.5) |
| Exceptions and audit | `controller-agent` | Cannot clear its own andons (3.9) |
| Break glass | The owner, with the static shim (4.4) | |

### 2.3 Tracks

| Track | Content | Waits for |
|---|---|---|
| V: verifier | Lane keys, store, verifier, required check | Nothing. Must be live before any F or A code PR merges (B12) |
| Phase 1 (F, L) | `forjar-agent` crate and the receipt predicate | V. Not W, M, `token_budget`, `model_server` or RDF shapes (13.2) |
| A: arbiter port | All arbiter crates into `forjar-arbiter*` | V, and the review verdict on this spec. Runs in parallel with phase 1 (B10). Neither track's exit depends on the other |
| Phase 2 | Neutral types, shapes, loops on the runner, `token_budget`, `model_server`, harness switch, prah's routing and quota, merge-queue entry | W and M, by item (13.5) |

---

## 3. Trust design

### 3.1 Threat

The author is an agent session on `host-a`. It can read this public repo, write any file its uid can write, and call GitHub with the `agents` App token. It must not be able to produce a passing review of its own PR.

### 3.2 Lane identity and key custody [G]

| Item | Design |
|---|---|
| Lane | A named reviewer with one model, one OS uid on `host-b` and one managed signing key. Lane ids are `[a-z0-9_-]+`, as the store gate requires [R: 25-27] |
| Where lanes run | On `host-b`, as a `service` per lane. Agents have no login there (B12). A lane fetches the diff from GitHub at the requested head SHA itself. It takes nothing from the author but `{repo, pr, head_sha}`. Its model API credential comes from the secret store (B12) |
| Private key | One managed, sign-only, non-exportable key per lane in the cloud key service; only that lane's role may call sign. No key file exists. No agent uid, and not the `agents` App, can use it. Algorithm and the wrapping into SSH signature form: to verify [G] |
| Public keys | One file in the repo being gated: `scripts/quorum-lane-keys` (SSH `allowed_signers` form: lane id, model id, validity window, key). Read from the PR base, like the allowlist. A PR cannot add a key and use it in the same PR |
| One key per lane | Two lanes with one key, or one key listed for two models, disqualify both lanes |
| Request | The author's session appends `{repo, pr, head_sha}` to a request queue the lane uids poll. A forged request only causes a real review of a real head |
| Model credentials | Each lane uid holds its own model credential on `host-b`. Whether `host-b` can run a Sonnet agent session and reach the Gemini panel: not measured (V04) |

### 3.3 What is signed

One verdict per lane per head. Format [G]: an SSH signature (`ssh-keygen -Y sign`, namespace `forjar-quorum-v1`; to verify) over the canonical JSON below. A shell gate can check it with `ssh-keygen -Y verify` and no new tool. The Rust predicate checks the same bytes; forjar has no signature crate today [R], so PR F04c carries a dependency decision.

| Field | Rule |
|---|---|
| `v` | `1` |
| `repo`, `pr` | Exact match with the PR; `pr` an integer literal |
| `head_sha` | 40 lowercase hex; equals the PR head. Any new push voids every verdict |
| `lane`, `model` | The lane id and the model the lane ran. `model` must equal the model on the key's line and be in the allowlist |
| `verdict`, `blockers_sha256` | `PASS` counts only with zero blockers |
| `scrub` | `clean` or `n/a` (3.8) |
| `issued_at` | `host-b` clock. Used only for the key's validity window. Never used to prove independence |

### 3.4 Receipt store

| Item | Design |
|---|---|
| Location | On `host-b`: `<store>/quorum/<repo>/<pr>/<head_sha>/<lane>.json` plus `.sig`. Same key order as today's store [R: store gate 7] |
| Writers | Lane uid: its own lane directory only (0700). Nobody else. The author cannot write, delete or read another lane's verdict |
| Isolation (replaces rev 2's timestamp clause) | A lane cannot read any other lane's directory. The verifier assembles the store-form receipt only after the lanes it needs have posted. Independence is structural, not inferred from clocks |
| Readers | Verifier uid. A read-only copy of blockers goes back to the author as a PR comment; the comment carries no authority |
| Assembled form | The existing store schema `{repo, pr, sha, author_model, verdicts:[{lane, model, verdict, blockers}]}` [R: 8], written by the verifier, so the unchanged shell gate can still judge it |
| Evidence | The committed `.quorum/<slug>.json` stays as evidence of the pre-push round and keeps gate E's floors. It is committed before review, so signing never moves the head |

### 3.5 Verifier

| Item | Design |
|---|---|
| Where | `host-b`, a locked cloud instance (B12), provisioned by forjar with existing types (`user`, `file`, `service`, `task`, `github_release`) plus one managed key per lane |
| v0 (track V) | Shell, authored through bashrs: the unchanged `quorum-store-gate.sh` and allowlist read from the PR base, then the signature step, then the gate E floors on the committed evidence file. All three must pass |
| v1 (after F04) | Adds the Rust predicate, built from the PR base commit and cached by commit. Shell and Rust must both pass. Removing the shell judge is a separate ruling (Q7) |
| Output | One check run `quorum/verified` on the head SHA, posted by a GitHub App with role `verifier` whose key exists only on `host-b` |
| Enforcement | Branch protection requires that check from that App (pinning a required check to one App: to verify). The `agents` App has no checks or statuses write permission (current permissions: not measured; V06 measures and fixes) |
| Unreadable input | Any missing or unreadable input is UNMEASURED and the check fails. No waiver flag exists |
| Later | Moves to a serverless function when W lands (B12). The key file and store layout do not change |

### 3.6 Gate E and gate R keep every floor

| Rule | How |
|---|---|
| Base-judged | The store gate, the allowlist, the lane-key file and the signature step are read from `MERGE^1`, as `lib/store.sh` does today [R: 48-49] |
| No floor removed | UC-08 is the conjunction of: every store-gate rule (1.1), every `receipt.sh` floor (1.1), and the signature rules (3.3). Rev 2's "gates shrink to a call" is withdrawn |
| Allowlist | `scripts/quorum-models.json` is authored in forjar and changed only by PR. Nothing renders it from a host. The fleet keeps its own copy in the private repo |
| Rust is never weaker | Differential test: for every input in the corpus, Rust PASS implies shell PASS (9, UC-08) |
| Existing tests | `test-gate-e-store.sh` and `test-gate-r-store.sh` are not rewritten and are not claimed as tests of the Rust predicate |

### 3.7 Attack paths, row by row (the reviewer's table)

| Attack | Closed by | Residual |
|---|---|---|
| Forged receipt: the author writes three verdicts | The author holds no lane key and cannot write the store. The verifier counts only verdicts whose signature checks against a key in the base copy of the key file | A lane model talked into PASS by text in the diff. Bounded by three models and by gate E's refutation and canary floors; not eliminated |
| Replay: copy old verdicts, rewrite `sha` and `pr` | `repo`, `pr` and `head_sha` are inside the signed bytes. A changed field breaks the signature | The same head in the same PR re-verified later is the same review; that is correct |
| Identity reuse: all lanes behind one App or account | Identity is the lane key, one per lane uid, not the App. Shape U16 rejects a shared key. Only the `verifier` App can post the required check | Compromise of `host-b` defeats all lanes. `host-b` is the root of trust; its drift is checked from `host-a` and by the owner |
| Clock games | No rule depends on a lane's timestamp order. `issued_at` comes from `host-b` | None known |
| Editing inputs on the shared host | The judge reads policy, allowlist and keys from git at the base commit, never from host files. Hook registrations move out of the agent's reach (3.10). Fact file and journals are audited from `host-b` (5.7). A swapped lane model fails: the model is bound to the key line | The hook window in 3.10 if the measurement fails |
| Self-cleared andon | 3.9 | None known: an all-agent andon clears only from `host-b` after two clean ticks (B22) |
| Weakened judge in a PR | Base-judged shell kept; the Rust judge is built from the base commit. The scheduler and verifier run pinned releases | The PR that first introduces a judge cannot be base-judged [R: store gate 32-35]; each such PR is listed in 13.1 as needing the owner |

### 3.8 Public-repo hygiene

| Rule | Design |
|---|---|
| Where the private-name scrub runs | On the private side only. Port PRs are opened first on a private staging mirror of forjar in `example/infra`'s organisation. The scrub and the lanes run there. Only a scrubbed head is pushed to public forjar. The lane verdict carries `scrub: clean` for that head |
| What public CI checks | Token and key patterns only (generic secret shapes). It has no private list. Publishing hashes of the list is rejected: short names can be guessed |
| Provenance | `VENDORED.md` in a ported crate carries the date, the licence grant and an opaque provenance id. The id-to-commit map lives in the private repo. No private hash is published |
| History | No git history is imported (B06) |

### 3.9 Andon clearing

A clear is a record `{andon, cleared_by, reason, at}`. It is refused when `cleared_by` is the resource the andon is on, a dependent of it, or the agent whose action raised it. Andons of class trust (verifier, lane, hook registration, break glass, scheduler pin) are cleared only from `host-b` or by the owner. An andon whose scope covers every agent clears itself from `host-b` once its condition is measured gone for two consecutive ticks; break-glass andons are cleared only by the owner (B22). Falsifier, added to UC-17: a fixture whose condition clears for one tick and then returns must not clear. Who may clear what is configuration in the private repo; the refusal rule is code.

### 3.10 Hook registrations

| Item | Design |
|---|---|
| Where | A system-level managed settings file owned by root, written by a root-run forjar `file` resource [G]. That Claude Code reads hooks from managed settings, that they take precedence over a user's settings, and that the agent uid has no sudo: to verify and not measured (PR I02) |
| If the measurement fails | Accepted risk, stated as contract UC-16: a removed registration is found within one tick (300 s), raises a trust andon on the first tick, and no merge control depends on a hook. The `gh` guard is defence in depth: its match rule is not measured, and a direct API call bypasses it. The server-side controls are App permissions and the required check |

---

## 4. Hooks, failure modes and break glass

### 4.1 Per-hook failure mode (B13)

The failure mode is a field of each hook entry, not one scalar for the harness.

| Hook | Events | `on_error` | `timeout_ms` [G, to measure in L01] |
|---|---|---|---|
| `slot-lock` | SessionStart, SubagentStart, SubagentStop [B] | `closed` | 1000 |
| `gh-guard` | Bash tool call [B] | `closed` | 250 |
| `compact-pressure` | not measured | `open_andon` | 250 |
| fourth hook | not measured | undeclared until I02 measures it | |

`closed`: an error or timeout denies the action and prints the break-glass pointer. `open_andon`: the action proceeds and one line goes to the andon spool. How Claude Code maps a hook's exit code and timeout to allow or deny: to verify in L01.

### 4.2 Latency budget before any hook PR (G3)

| Item | Design |
|---|---|
| Binary | `forjar-hook`, a small separate binary in `forjar-agent`. It does not link the forjar CLI |
| PR L01 | Lands the no-op shim and a bench that fails above the budget. Proposal to measure: p99 cold start at most 50 ms on the CI runner and on `host-a`, 1,000 runs. The measured number replaces the proposal in this table |
| Order | L01 merges before F06 (hook bodies). F06's timeouts are set from L01's result |

### 4.3 Failure containment

| Failure | Behaviour |
|---|---|
| One agent unreadable | `agent_observe` marks that agent UNMEASURED and raises an andon scoped to that agent. The loop continues over the rest of the roster. `supervise` acts per agent on that agent's own fresh state. A loop-level andon is raised only when the roster itself is unreadable |
| Telemetry collector or ingest down (G6; phase 2) | Turn records are written first to a file spool on the host. Budgets read, in order: ledger, spool, last known total plus the estimate debited per assignment. Assignment never stops for a telemetry outage. An andon scoped to the ledger is raised |
| Fact file stale | The scheduler keeps the last good limits, raises no limit, opens no new pool, and raises an andon. It does not stop assigning |
| Budget source not yet built (G8; phase 2) | Whether a counting proxy is possible for subscription accounts: not measured. Token budgets are not enforced until a source is measured (13.5) |
| `forjar-hook` broken or missing | Closed hooks deny. Sessions cannot start. This is the deadlock 4.4 exists for |

### 4.4 Break glass (B14)

| Item | Design |
|---|---|
| Form | One static POSIX shell file, root-owned, runnable by the owner only. Installed by a forjar `file` resource, but it calls no forjar binary and needs no agent session |
| Actions | `hooks-off`: swap the managed settings file for a pre-rendered copy with no hooks. `pin-previous`: point the `forjar-hook` path at the previous binary kept on disk. `status` |
| Every use | Appends one line to an append-only log and sets a flag file. `host-b` pulls both and raises a trust andon. The andon is cleared by the owner only |
| Falsifier | Drill on the `local` provider and once on a lab host: with the forjar binaries renamed away and no agent session, the shim restores session start; the log line and the andon exist. A shim that references `forjar` fails a static test |

---

## 5. The arbiter port (track A)

### 5.1 Crate layout [G]

| forjar crate | Takes | Rust files, lines |
|---|---|---|
| `crates/forjar-arbiter-core` | Decision core | 18; 6,850 |
| `crates/forjar-arbiter-batch` | Batch runner | 27; 3,732 |
| `crates/forjar-arbiter-metrics` | Metrics types | 1; 182 |
| `crates/forjar-arbiter` | Daemon and CLI, split into modules under 500 lines | 223; 104,738 |
| `crates/forjar-arbiter-web` | Monitor web view. Today it is outside the arbiter workspace with its own lock file [B]. Here it is a normal member; its lock file is dropped. If it targets WASM, `default-members` must exclude it from host builds (not measured) | 4; 932, plus 2,968 lines of end-to-end tests |

Dependency rule: `forjar-arbiter*` may depend on `forjar-agent`; never the reverse. The journal auditor depends on neither. A `cargo metadata` test asserts both.

### 5.2 Sized PR series

| Series | Content | PRs (file-rounded at 400 lines) | Gate before it starts |
|---|---|---:|---|
| A00 | Empty crates, `VENDORED.md`, token-pattern test, dependency-direction test | 1 | V complete |
| A01 | Core | 26 | A00; review verdict on this spec |
| A02 | Batch | 29 | A01 |
| A03 | Metrics | 1 | A00 |
| A04 | Daemon and CLI, in dependency order, callers of `forjar-agent` first (5.6) | 386 | A01 to A03; the matching F PR for each dedup row |
| A05 | Web view and its end-to-end tests | 13 | A04 |
| A06 | Manifests, verb files, small neutral fixtures | 8 | with the code they serve |
| A07 | Shadow and cutover (private repo) | 3 | all of the above |
| **Total** | | **467 listed; floor 307 by lines** | |

Every moved file over 500 lines is split in the PR that moves it: 87 files, 76,838 lines. "Moves unchanged" is withdrawn. Elapsed time and merge rate: not measured. Ruled (Q6): track A may use verified-move PRs up to 1,500 lines, where a tool proves the moved lines equal the tagged source and review covers only the split and the scrub. The floor is then 82 PRs by lines (122,626 / 1,500). The per-series re-count by file is owed with the sized series: not measured.

### 5.3 Fixtures

13,574 lines of fleet fixtures, policy and golden files stay private. 64 test files (30,524 lines, upper bound) reference private names and get neutral fixtures written by hand, in the PR that moves each test. Each such PR states its fixture line count. The 95% floor must hold on the neutral fixtures alone. Arbiter's coverage today is not measured, so whether A04 meets 95% as moved is not known; PR I04 measures it per crate before A01 opens. Private fixtures keep running against the public crates from the private repo, as an extra test, never as the coverage source.

### 5.4 The version pin as a declared field

| Item | Design |
|---|---|
| Field | `sched_version` on the scheduler declaration, with `sched_pin: previous_line`. Phase 2 makes it a neutral `scheduler` type. Until then it is a `github_release` plus a `service` plus a `task` whose `completion_check` executes `forjar-arbiter --version` on the box |
| Meaning of "previous release" (ruled, Q3) | The newest patch of the minor line before the CLI's line. With the CLI on 1.36.x the daemon runs the newest 1.35.z |
| Drift check | Derived fact `schedPinIsPreviousLine`, computed from the ordered tags in `docs/roadmaps/releases.yaml`. Fails when the daemon equals the CLI's line, or lags by two lines or more, or is not that line's newest patch |
| Falsifiers | A declaration with `sched_version` equal to the CLI version fails validate. A box running a different version than declared fails drift. Both tests are red before the check exists |

### 5.5 Compatibility across N and N-1, and hotfix

| Item | Design |
|---|---|
| Schema ids | The fact file, the loop-state file and the assignment journal each carry an integer `schema` |
| Writer rule | The CLI at N writes only what the daemon at N-1 reads: additive fields only within a schema id. Removing or renaming a field takes two lines (add, then remove) |
| Reader rule | The auditor and CLI at N read journals written by N-1 and N |
| Contract UC-14 | Each release commits a frozen schema and golden files for all three. The test at N fetches N-1's schema from its tag and validates N's writer output against it, and parses N-1's goldens with N's reader. Red when a required field is added or a field is dropped |
| Hotfix | A scheduler fix is cut as a patch on the pinned line (1.35.z+1) from a release branch, and the daemon picks it up at once under 5.4. One release, not two. The same fix is also merged forward |
| Override | `sched_pin_override: {version, ticket, expires}` raises a trust andon for as long as it is set |

### 5.6 Dedup map against `forjar-agent`, by function

Inferred from module names and sizes in the private table; contents not read. One owner per function; the other side becomes a caller in the PR that moves it.

| Function | In forjar today | In prah [B] | In arbiter (size) | Single owner |
|---|---|---|---|---|
| Quorum receipt check | Shell store gate and floors [R] | Receipt check | Two receipt modules (about 460 lines plus tests) | `forjar_agent::quorum`. Whether arbiter's batch receipt is the same kind: not measured (I04) |
| Signing | None [R] | None known | A signer (65 lines) and an own SHA-256 module (125) | `forjar_agent::sign`; hash from the workspace dependency |
| Budget | None | Quota logic (shell) | A budget module (about 500) | `forjar_agent::budget` as a pure function; the scheduler calls it (phase 2 for token budgets) |
| Routing | None | Route logic (shell), R-1 to R-7 | Two routing modules (about 1,130) | `forjar_agent::route`, pure; values stay private |
| Local admission | None | `lanes local probe|admit|review` | An admission module (about 700) | `forjar_agent::admission`. Phase 2, and unused by any counted lane (B08) |
| Instance lock | None | Slot lock, one orchestrator per repo path | An instance lock (150) | `forjar_agent::lock` |

### 5.7 What replaces the lost separation between monitor and monitored

Rev 2 had forjar monitoring a separate arbiter. Both are now one codebase. The replacement is the journal auditor.

| Property | How |
|---|---|
| Different code | The auditor lives in the main `forjar` crate and must not depend on any `forjar-arbiter*` crate (test in 5.1). It re-derives UC-11 (one live lease per work item) and, in phase 2, UC-09 from the journal alone |
| Different release | The auditor runs release N; the daemon runs N-1 |
| Different host and uid | It runs on `host-b` and pulls the journal read-only from `host-a` |
| Ground truth outside the journal | It compares the journal with what `sense` observed (which work item each live session's launch line names) and, once W ships, with GitHub events per PR. A lease in the journal with no session, or a session with no lease, is a finding |
| Deadman | `host-b` raises an andon when the newest loop-state tick is older than two intervals. `host-a` checks `host-b`'s heartbeat the same way |
| Falsifier | A synthetic journal with a double assignment trips the auditor while the daemon's own tests are disabled; a mutant that makes the daemon skip a journal line is caught by the session cross-check |

---

## 6. Example (invented names)

Phase tags: `# P1` usable in phase 1 or track V with existing types; `# P2` needs phase 2 types. Values marked `# [G]` are placeholders. `0` in a budget is an invalid placeholder on purpose.

```yaml
version: "1.0"
name: usf-host-a

external:            # declared elsewhere; named here so no reference dangles
  identities: [keeper-id, agents-id, verifier-id]     # service identities (companion)
  collectors: [lab-collector]                         # companion W20
  owners: [fleet-rules]                               # rule set that owns loops
  consumers: [runner-keeper]                          # runner fleet, RUNNER-IMG spec

resources:
  harness:                                            # P2 (prah until then)
    type: harness
    harness_engine: forjar-agent
    harness_version: "1.36.0"                         # [G]
    harness_verify_checks: 0                          # N not measured; 0 fails validate
    harness_settings: managed                         # 3.10; root-owned file
    harness_hooks:
      - {entry: slot-lock, events: [SessionStart, SubagentStart, SubagentStop], on_error: closed, timeout_ms: 1000}
      - {entry: gh-guard, tool: Bash, on_error: closed, timeout_ms: 250}
      - {entry: compact-pressure, on_error: open_andon, timeout_ms: 250}   # event not measured
    harness_break_glass: /usr/local/sbin/factory-break-glass                # 4.4
    harness_slot_cap: 8                               # [G]
    harness_orchestrator_scope: repo_path_per_host
    harness_trailer: Pmat-Ticket
    harness_policy_dir: fleet/policy                  # private repo; pinned by hash
    harness_quorum: review

  review:                                             # P2 as a type; the lanes run in track V
    type: quorum
    quorum_lanes_min: 3
    quorum_pool:                                      # order is the selection order
      - {lane: fable,  model: claude-fable-5-2,    key: lane-fable}
      - {lane: gemini, model: gemini-4-argon-high, key: lane-gemini}
      - {lane: sonnet, model: claude-sonnet-5-5,   key: lane-sonnet}
      - {lane: haiku,  model: claude-haiku-5-5,    key: lane-haiku}
      - {lane: gpt,    model: gpt-5,               key: lane-gpt}
    quorum_select: first_3_not_author                 # per PR, after removing every commit-author model
    quorum_author_sets_max: 2                         # satisfiable for any 1 or 2 author models
    quorum_exclude_author_model: true
    quorum_local_lanes: 0                             # B08
    quorum_waiver: false
    quorum_store: {host: host-b, form: store, bind: [repo, pr, head_sha], signed: ssh-ed25519}
    quorum_keys_file: scripts/quorum-lane-keys        # read from the PR base
    quorum_allowlist: scripts/quorum-models.json      # authored in the gated repo; never rendered
    quorum_verifier: verifier
    quorum_evidence: ".quorum/<slug>.json"
    quorum_trailer: Pmat-Ticket

  verifier:                                           # P1: existing types on host-b
    type: service
    machine: host-b
    name: quorum-verifier
    depends_on: [gh-verifier]

  scheduler:                                          # P1 as github_release + service + task; P2 as a type
    type: scheduler
    sched_engine: forjar-arbiter
    sched_version: "1.35.2"                           # [G]
    sched_pin: previous_line
    sched_fact_file: state/usf/facts.json
    sched_journal: state/usf/assignments.jsonl
    sched_schemas: {fact: 1, journal: 1, loop_state: 1}
    sched_auditor: {host: host-b, deadman_intervals: 2}

  repo-agent-a:                                       # P2
    type: agent
    agent_role: repo                                  # controller | repo | operator
    agent_harness: harness
    agent_model: claude-sonnet-5-5
    agent_account: account-1
    agent_lane: handoff/repo-agent-a/LANE.md
    agent_workspace: /srv/factory/agents/repo-agent-a
    agent_socket: repo-agent-a                        # never "default"
    agent_repo: example/repo-a
    agent_priority: p0
    agent_state: active
    agent_output_within_s: 1800                       # B20
    agent_api_budget: gh-agents
    agent_restarter: supervise
    tags: [fleet]

  controller-agent:                                   # P2; other fields as repo-agent-a
    {type: agent, agent_role: controller, agent_harness: harness, agent_model: claude-opus-5-5, agent_account: account-1,
     agent_lane: handoff/controller-agent/LANE.md, agent_socket: controller-agent, agent_repo: example/infra,
     agent_output_within_s: 900, agent_inbox: orders, agent_api_budget: gh-agents, agent_restarter: supervise, tags: [fleet]}

  pr-workers:                                         # P2
    type: agent_pool
    pool_kind: headless
    pool_harness: harness
    pool_model: claude-haiku-5-5
    pool_min: 0
    pool_max: 8                                       # [G]; must fit harness_slot_cap
    pool_scheduler: scheduler
    pool_one_item_per_worker: true
    pool_lease_s: 3600                                # [G]
    pool_api_budget: gh-agents

  roster:                                             # P2; generated, replaces the hand-kept TSV
    type: roster
    roster_select: {tag: fleet}
    roster_path: fleet/roster.tsv
    roster_consumers: [sense, supervise, scheduler]

  sense:                                              # P2
    type: loop
    loop_owner: fleet-rules
    loop_schedule: {every_s: 300}
    loop_mode: shadow                                 # shadow | act
    loop_inputs: [{from: roster, kind: roster}, {from: tmux, kind: observed}]
    loop_outputs: [{to: state/usf/loop-state.jsonl, kind: journal}]
    loop_start_at: observe
    loop_steps:
      observe: {task: agent_observe, over: roster, on_item_error: {mark: unmeasured, andon_scope: item, continue: true}, catch: [{errors: [roster_unreadable], next: andon}], next: write}
      write:   {task: fact_write, end: true}
      andon:   {task: andon_raise, scope: sense, end: true}

  supervise:                                          # P2
    type: loop
    loop_owner: fleet-rules
    loop_schedule: {every_s: 300}
    loop_mode: shadow
    loop_inputs: [{from: sense, kind: loop_state, max_age_s: 600, per: agent}]
    loop_limits: {max_restarts_per_tick: 3, restart_cooldown_s: 600, max_restarts_per_agent_per_day: 2}
    loop_start_at: decide
    loop_steps:
      decide:
        choice:
          - {when: {path: $.agent.session, in: [missing]}, next: spawn}
          - {when: {path: $.agent.socket_ok, in: [false]}, next: restart}
          - {when: {path: $.agent.model_ok, in: [false]}, next: restart}
          - {when: {path: $.agent.idle_class, in: [dead]}, next: restart}
        default: hold                                 # idle with work is the scheduler's (B20)
      spawn:   {task: agent_spawn, catch: [{errors: [all], next: andon}], end: true}
      restart: {task: agent_restart, catch: [{errors: [all], next: andon}], end: true}
      andon:   {task: andon_raise, scope: $.agent.id, end: true}
      hold:    {succeed: true}

  deploy-checkout:                                    # P2
    type: checkout
    checkout_repo: example/infra
    checkout_path: /srv/factory/live/infra
    checkout_ref: origin/main
    checkout_dirty_max_s: 3600
    checkout_ff: {policy: ff_only, on_dirty: refuse_and_andon, on_diverged: refuse_and_andon}
    checkout_live_edit: {capture: branch_and_pr, pr_within_s: 1800, andon_at_s: 3600}
    checkout_consumers: [runner-keeper]

  orders:                                             # P2
    type: order_channel
    orders_to: controller-agent
    orders_path: handoff/controller-agent/ORDERS.md
    orders_journal: state/usf/orders.jsonl
    orders_writers: [supervisor, scheduler]
    orders_ack: {timeout_s: 900}                      # [G]
    orders_on_unacked: {redeliver_max: 2, then: andon}

  gh-keeper:   {type: api_budget, budget_app: example-keeper,   budget_role: keeper,   budget_limit_per_hour: 12500, budget_floor: 2500, budget_identity: keeper-id}     # P2
  gh-agents:   {type: api_budget, budget_app: example-agents,   budget_role: agents,   budget_limit_per_hour: 12500, budget_floor: 1500, budget_identity: agents-id, budget_may_write_checks: false}
  gh-verifier: {type: api_budget, budget_app: example-verifier, budget_role: verifier, budget_limit_per_hour: 12500, budget_floor: 500,  budget_identity: verifier-id, budget_may_write_checks: true}

  cheap-local:                                        # P2; B08: cheap work only
    type: model_server
    server_bind: 127.0.0.1
    server_port: 8081
    server_roles: [cheap_work]                        # quorum_lane and quota_fallback are rejected values
    server_api: unknown                               # not measured
  tok-account-1:                                      # P2
    type: token_budget
    tbudget_window_s: 0                               # not measured; 0 fails validate
    tbudget_limit_tokens: 0                           # not measured; 0 fails validate
    tbudget_on_floor: throttle                        # route_to_local is not allowed (B08)
  token-ledger: {type: log_sink, log_store: {kind: sqlite}}   # P2; log_sink is planned in companion W01, not existing
```

Quorum satisfiability for this example. Author models declared above: Sonnet (`repo-agent-a`), Opus (`controller-agent`), Haiku (`pr-workers`). The spec PR's author is Fable 5.2.

| Author model set | Lanes left, in pool order | First three | At least 3 |
|---|---|---|---|
| Sonnet | fable, gemini, haiku, gpt | fable, gemini, haiku | yes |
| Haiku | fable, gemini, sonnet, gpt | fable, gemini, sonnet | yes |
| Opus | all five | fable, gemini, sonnet | yes |
| Fable 5.2 | gemini, sonnet, haiku, gpt | gemini, sonnet, haiku | yes |
| Any two of the above | at least three of five | | yes |
| Three author models | two | | no: the PR is refused; split it |

A pool of exactly Fable 5.2, Gemini and Sonnet (B15) is satisfiable only when the author is none of the three. For a Sonnet-authored or Fable-authored PR it leaves two lanes. That is why the pool above has five, and why Q1 exists.

Generator rules. `roster` is a pure function of the selected agents. `agent_pool` renders limits into the fact file and launches nothing; the scheduler launches workers. `loop` expands to a neutral workflow plus schedule plus owner, and `shadow` logs every acting task and does nothing. `quorum` renders nothing into any git checkout. Operator sessions are declared with `agent_role: operator` and are exempt from the model shape and from restart (B20).
<!-- PART 2 -->

# FJ-USF-001 rev 3, part 2: drift, shapes, contracts, plan, dispositions

Part 1 holds the rulings (B01 to B21), facts, trust design, failure modes, arbiter port and example. Tags and invented names are as in part 1.

---

## 7. Drift and read-back

A failed read is `Err` and becomes UNMEASURED. UNMEASURED blocks action on that resource only, and raises an andon scoped to it after two consecutive ticks (first tick for trust-class resources).

| Field | Read | State |
|---|---|---|
| Harness | `forjar agent verify`: strict parse of `verify: N/N OK`; anything else, a non-zero exit or a timeout is UNMEASURED | Code in phase 1 (F07). N not measured |
| Hook registrations | Hash of the managed settings file; each command resolves to the pinned `forjar-hook` | 3.10 |
| Slots, orchestrator singleton | Lock state cross-checked against live processes | Lock location not measured |
| Session, socket | Every tmux server socket enumerated; findings `wrong_socket`, `unmanaged_session` | to verify |
| Effective model | No measured source exists. Candidates for I02: a transcript field, the launch line, turn spans (phase 2). F03 takes the model as an argument; F08 is blocked on I02 | not measured |
| Idle class | Pane activity and capture hash; must reproduce the old scanner's verdicts in shadow first | not measured |
| Scheduler pin | Execute `forjar-arbiter --version` on the box | 5.4 |
| Assignments | Journal, read by the auditor on `host-b` | 5.7 |
| Verifier and lanes | From `host-a`: heartbeat; key file hash equals the base copy; lane directory modes | Track V |
| Checkout, orders, API budget | As rev 2: `git status --porcelain=v2` with a first-seen-dirty stamp; journal length and prefix hash; rate-limit endpoint plus wrapper counters | Phase 2 |
| Token usage, model server | Sources not measured | Phase 2 |

---

## 8. Shapes (phase 2; B05)

Counts: 17 numbered shapes, U01 to U17. 22 node shapes, counting four observed-graph variants (U01o, U06o, U09o, U14o) and U13b. Rev 2 said 15 and had 20. Phase 1 uses none: it adds no resource type.

| Shape | Constrains | Change from rev 2 | One bad input |
|---|---|---|---|
| U01, U01o | Agent has harness, account, lane file, an allowed model unless `operator`; observed model and socket match | none | unknown model |
| U02 | Workspace under a declared root; socket matches the name pattern; derived `socketIsDefault` is false | Reworded: `default` matches the pattern and is rejected by the derived fact. It is not "unrepresentable" | socket `default` |
| U03 | One restarter; one orchestrator per repo path; output bound | none | two restarters |
| U04 | Roster generated and complete | none | hand-edited row |
| U05 | Loop has one owner, a schedule, failure handling, and `perItemAndon` true for any step that runs over a roster | New flag | a roster step with only a run-level catch |
| U06, U06o | Checkout declared clean; dirty age at most 3600 s | none | dirty 61 min |
| U07 | Order channel append-only with ack | none | no ack |
| U08 | Below | Role `verifier`; only it may write checks | `agents` App with check write |
| U09, U09o | Version pin; `hooksRegisteredCount` equals `hooksDeclaredCount`, at least 1; every hook has `on_error` and `timeout_ms`; `slot-lock` and `gh-guard` are `closed`; settings are `managed`; policy pinned; no secret pattern | Count bound to the declared list; per-hook mode | a hook with no `on_error` |
| U10 | `lanesMin` at least 3; pool at least 4; models distinct and allowlisted; author excluded; no waiver; `localLaneCount` 0; store and lanes off the agent host; signed; keys from base | Local lane removed; store and signature added | a local lane; a store on `host-a` |
| U11 | `quorumSatisfiableForEveryAuthorSet` up to `quorum_author_sets_max` | Was "every author model" over a pool of three | a three-lane pool with an in-pool author |
| U12 | One scheduler, the declared one; min at most max; fits the slot cap; one item per worker | Scheduler is a resource, not a string | two schedulers |
| U13, U13b | Window at least 60 s and limit at least 1, so zero placeholders fail; `onFloor` in `throttle`, `andon` | `route_to_local` removed | window 0 |
| U14, U14o | Bind `sh:in ("127.0.0.1" "::1")`, or derived `bindOverrideListed` true; roles within `cheap_work` | `hasValue` could not be overridden; gated roles removed | role `quorum_lane` |
| U15 | Spool path declared; store is a `log_sink` (planned, W01); no export off the LAN | Spool added | no spool |
| U16 | Below | New | two lanes, one key |
| U17 | Below | New | pin equals the CLI line |

```turtle
fj:U08_AppRoleAndBudget a sh:NodeShape ; sh:targetClass fj:ApiBudget ;
  sh:property [ sh:path fj:roleAppCount ; sh:hasValue 1 ] ;
  sh:property [ sh:path fj:appRoleCount ; sh:hasValue 1 ] ;
  sh:property [ sh:path fj:role ; sh:in ( "keeper" "merge" "agents" "webhook" "verifier" ) ; sh:minCount 1 ] ;
  sh:property [ sh:path fj:checkWriterIsVerifierOnly ; sh:hasValue true ] ;
  sh:property [ sh:path fj:verifierKeyOnAgentHost ; sh:hasValue false ] ;
  sh:property [ sh:path fj:floor ; sh:minCount 1 ; sh:minInclusive 1 ] .
fj:U16_LaneIdentity a sh:NodeShape ; sh:targetClass fj:QuorumLane ;
  sh:property [ sh:path fj:key ; sh:minCount 1 ; sh:maxCount 1 ] ;
  sh:property [ sh:path fj:keySharedWithOtherLane ; sh:hasValue false ] ;
  sh:property [ sh:path fj:keyModelEqualsLaneModel ; sh:hasValue true ] ;
  sh:property [ sh:path fj:laneUidSharedWithOtherLane ; sh:hasValue false ] ;
  sh:property [ sh:path fj:laneHostHasAgentLogin ; sh:hasValue false ] .
fj:U17_SchedulerPinned a sh:NodeShape ; sh:targetClass fj:Scheduler ;
  sh:property [ sh:path fj:schedulerCount ; sh:hasValue 1 ] ;
  sh:property [ sh:path fj:schedPinIsPreviousLine ; sh:hasValue true ] ;
  sh:property [ sh:path fj:auditorDependsOnScheduler ; sh:hasValue false ] ;
  sh:property [ sh:path fj:auditorHostIsSchedulerHost ; sh:hasValue false ] .
```

U08 keeps one App per role. Lane identity is the lane key (U16), not an App, so the two no longer conflict.

Diff shapes: no plan may remove a restarter, raise the dirty bound, drop an ack, lower a floor or `lanesMin`, set a waiver, remove a hook, change a `closed` hook to open, lower `verifyChecks`, add a scheduler, add a local lane, move the store or a lane to a host with an agent login, or set a pin override without a ticket.

Derived facts are planner code the shapes cannot see. Each gets its own property test. Their count is not measured (rev 2 estimated 35; U16 and U17 add about ten).

---

## 9. Contracts and falsifiers

Every requirement names a test that goes red before the code exists. "Synthetic" data is generated or hand-built and labelled so.

| Id | Requirement | Track | Falsifier | Data |
|---|---|---|---|---|
| UC-01 | An active agent produces output within its bound, or is reported idle, restarted or raised | P2 | Property test on a virtual clock; a mutant that drops the idle report dies | synthetic |
| UC-02 | One restart in flight; none inside the cooldown; never on `working` or UNMEASURED | P2 | Two racing loops; mutant "restart on UNMEASURED" dies | synthetic |
| UC-03 | Every order ends acked or escalated; file is a byte prefix of any later file | P2 | Crash and duplicate delivery | synthetic |
| UC-04 | A dirty checkout gets a PR by 30 min or an andon by 60; no local byte is overwritten | P2 | Temp-repo interleavings; dirty at 61 min with no andon is red | synthetic |
| UC-05 | Non-keeper consumers cannot draw on the keeper App | P2 | Fake rate-limit API under generated load | synthetic |
| UC-06 | Declared equals running: verify exactly N of N; roster equals `render(select(agents))` | F07; rest P2 | `3/4 OK`, timeout, missing registration each classified; RD-1 | synthetic and RD-1 |
| UC-07 | Loop runs never overlap; shadow has no effect; one unreadable agent does not stop the rest | P2 | Shadow issues zero adapter writes; with one unreadable fake agent the others are still supervised | synthetic |
| UC-08 | The receipt predicate: every store-gate rule, every gate E floor, every signature rule (3.6) | F04, V | Each single-field corruption fails. Differential: Rust PASS implies shell PASS. Forged, replayed, wrong-key, shared-key and expired-key verdicts fail. The mutations named in the store gate's own `# mutation:` line [R: 173] turn the Rust tests red too | synthetic, RD-2, RD-3 |
| UC-09 | No assignment or turn overdraws a budget | P2 | Pure-function property test; Kani on the comparison | synthetic |
| UC-10 | A local model server serves cheap work only | P2 | A `quorum_lane` or `quota_fallback` role fails validate | synthetic |
| UC-11 | Each work item has at most one live lease; every item ends done, released once per expiry, or cancelled | A, auditor | Model scheduler with duplicates and crash-restart. The auditor trips on a double lease with the daemon's tests disabled | synthetic |
| UC-12 | The ledger equals the sum of turn records; an outage degrades to the spool | P2 | Duplicate, late, out-of-order records leave totals unchanged; collector killed: assignment continues and an andon is raised | synthetic |
| UC-13 | Lane isolation and key custody | V | Executed on `host-b`: a lane uid cannot read another lane's directory or key; a login from the agent uid on `host-a` is refused | RD-3 |
| UC-14 | Fact file, loop state and journal are compatible across N and N-1 | A | 5.5 | goldens per release |
| UC-15 | The scheduler runs the declared, previous-line release | A | 5.4 | synthetic and the box |
| UC-16 | Only if 3.10's measurement fails: a removed hook registration is found within one tick | P2 | Fake settings file with one registration removed | synthetic |
| UC-17 | No andon is cleared by a member of its own scope | F09 | Property test over generated scope graphs; a self-clear is refused | synthetic |
| UC-18 | A tick missed by two intervals is detected off-host | V10 | Virtual clock: stop `sense`; the andon fires between two and three intervals. One drill on the lab hosts | synthetic and a drill |
| UC-19 | Break glass works with no forjar binary and no session, and always leaves a log line and an andon | V11 | 4.4 | a drill |
| UC-20 | No private name reaches the public repo; public CI checks token patterns only | V12, F01 | A planted private name on the staging mirror blocks the public push. A planted token-shaped string fails public CI | synthetic |
| UC-21 | Hook latency is within budget; each hook fails in its declared mode | L01, F06 | Bench above budget is red. A hook that sleeps past its timeout: `closed` denies, `open_andon` allows and writes one spool line | synthetic |

The companion's C-25 (no merge without receipt and trailer) is UC-08 plus the required check `quorum/verified`.

Real-data checks. Each can fail on data nobody wrote for the test.

| Id | Check | Runs |
|---|---|---|
| RD-1 | The roster generator against every historical commit of the hand-kept roster in the private repo: byte-equal, or the diff is listed | Private side |
| RD-2 | The Rust evidence-floor verdict equals the `receipt.sh` verdict on each of the 188 committed receipts [R] | Public CI (F04d) |
| RD-3 | On the real `host-b`, against one real forjar PR: forged, replayed, wrong-key and shared-key verdicts are each refused, and one honest three-lane review passes | Drill (V07) |

Labelling rule: every synthetic fixture file starts with `synthetic: true`. A test fails if a fixture without that header is read by a test whose name does not start with `real_`.

---

## 10. Enforcement chain

| Stage | Phase 1, tracks V and A | Phase 2 adds |
|---|---|---|
| 1 Author | Lint of the lane-key file; struct validation of existing types | Shapes U01 to U17 |
| 2 Render | None | Launch lines, roster, fact file, managed settings |
| 3 Build | forjar's gates on each new crate: 95% lines, 500-line files, clippy, mutants on the diff; UC-08 and UC-13 to UC-21 | UC-01 to UC-07, UC-09 to UC-12 |
| 4 Pre-apply | None | Diff shapes |
| 5 Post-apply | `completion_check`s on `host-b` execute the binaries and the permission probes | Observed-graph shapes |
| 6 Canary | RD-3 before the required check is switched on; scheduler shadow before cutover (A07) | Harness, loops |
| 7 Runtime | The verifier's check per PR; the auditor; the deadman | Monitors for the rest |

No stage has a skip flag. Andons are scoped to a resource and its dependents and are cleared under 3.9.

---

## 11. Replay, shadow and fixtures

| Item | Design |
|---|---|
| Inputs | Loop-state history (may be overwritten), pane verdict format, order timestamps, action logs: not measured. I02 measures them and starts an append-only loop-state journal |
| Commands (phase 2) | `forjar local fleet import`, `replay`, `diff`; `forjar watch-contracts --from` |
| Shadow | Both decide; the old acts. Compare per agent per tick. Intended differences are listed up front: relocating default-socket sessions, restarting on model mismatch, reporting idle instead of nudging |
| Exit [G] | 3 days for read-only loops and 7 for acting loops, with every difference classified and zero "new would restart a working agent" |
| Cutover | One script at a time; rollback is one YAML revert. The same pattern covers the hook engine (report-only beside prah's hooks) and the scheduler (A07: the `forjar-arbiter` build decides in shadow beside the private build on the same inputs) |
| Acceptance fixture | The five incidents of 1.2 are **synthetic** histories, hand-built and labelled. The recorded data cannot hold them: there were no turn spans, no wrapper counters and no first-seen-dirty stamp on those days [B]. Expected findings: `wrong_socket` on the first tick; model mismatch on the first tick after the switch; an andon at minute 60; a refusal at the deploy step; the draining consumer named |
| Real data | RD-1, RD-2, RD-3 (section 9) |

---

## 12. Where things live

### 12.1 prah

| Item | Fate | When |
|---|---|---|
| Core, lint and the generic parts of exec (slot lock, model gate, receipt check) | Ported to `forjar-agent` as a fresh copy | Phase 1 |
| Hook shell | Replaced by `forjar-hook`; deleted after the host switch | Report-only in phase 1; switch in phase 2 |
| Route and quota logic, model-gate shell | Replaced by `forjar_agent::route` and `budget` | Phase 2 (B04) |
| Local-lane verbs | `forjar_agent::admission`; no counted lane uses it (B08) | Phase 2 |
| CLI | Verbs reappear as `forjar agent <verb>` | With each function |
| Policy files | Copied to the private repo now (I01); prah reads its own copy until the switch | Phase 1 copy; phase 2 move |
| The two skills, the harness spec | Private repo | Phase 2, with the switch |
| `install.sh`, `verify.sh` | Replaced by the harness apply and `forjar agent verify` | Phase 2 |
| Tests, contracts, docs | Follow their subject. Counts and sizes not measured (I02) | |
| Licence | Licence files added before the freeze tag; third-party code audited first (P01) | Now |

### 12.2 Private repo and lab hosts

The four timer scripts and the hand-kept roster are replaced in phase 2. Lane files and the orders file stay, declared and hashed. New now: `host-b`'s YAML, lane and verifier services, the scrub and its list, the staging mirror, the per-file arbiter table, private fixtures. Whether the forjar binary is on each host today: not measured. The loop-state schema: not measured, so "same schema" is not claimed.

### 12.3 forjar gains

Phase 1 and track V: `crates/forjar-agent`, `scripts/quorum-lane-keys`, the signature step, one allowlist entry. Track A: the five `forjar-arbiter*` crates and the auditor. Phase 2: the neutral types, shapes, contracts, loops, replay tooling and one example directory. Rev 2's shell-file reduction estimate is withdrawn until I02 counts the files.

### 12.4 When prah can be archived

Not in phase 1. All of these must hold, then 14 days [G] must pass:

1. `forjar-hook` is the registered hook engine on every host, after parity (I05).
2. Routing and quota run from `forjar-agent` on every host. This needs the phase 2 budget source, which is not measured (G8).
3. The skills and the harness spec are served from the private repo.
4. No host unit, settings file or skill references the prah repo (an executed check on each host).

Earliest date: not measured. It is after phase 2's harness switch, which itself waits on W for the neutral types.

---

## 13. PR plan

### 13.1 Rules

Every code PR: about 400 changed lines or fewer, source files under 500 lines, 95% line coverage, clippy clean, `make dogfood`, a failing test first, no Python, a `Pmat-Ticket:` trailer, and three non-author lanes. Docs: S01 and S02 are docs-only and are exempt from the 400-line rule. Track A verified-move PRs may reach 1,500 lines when a tool proves the moved lines equal the tagged source; review then covers the split and the scrub only (B10). Nothing else is exempt. Whether `pmat comply` file health counts Markdown is not measured. PRs that introduce a judge cannot be judged from base [R: store gate 32-35] and need the owner's decision: V02, V03, V08.

### 13.2 Spec and verifier

Track V is complete when V01 to V07 and V10 to V12 are merged. No F or A code PR merges before that (B12). V08 comes later, inside phase 1.

| Id | Repo | Depends on | Lands | Red first |
|---|---|---|---|---|
| V01 | forjar | none | Fable 5.2 in `scripts/quorum-models.json`, both maps; judged by the base gate (B15) | A store receipt with a `claude-fable-5-2` lane: refused before, counted after |
| S01 | forjar | V01 | This spec as two files split at the part boundary; records the `PMAT-838` reversal | Docs only. Its gate is the review in section 15 |
| S02 | forjar | S01 | Companion amendments (section 14) | A doc test that fails while companion 13.1 still says the build waits |
| V02 | forjar | V01 | `scripts/quorum-lane-keys` (format, no keys yet) and the signature step script with its `# mutation:` line | Unsigned, wrong-key, shared-key and replayed verdicts must each be refused; red because the script is absent |
| V03 | forjar | V02 | `lib/store.sh` step 3: the signature step read from `MERGE^1`, ANDed, for PRs merged after a recorded `sig_floor` | A store receipt that passes today but has no signatures must be refused after the floor |
| V04 | infra | none | `host-b` by forjar: one uid per lane and one for the verifier, one managed sign-only key per lane, model credentials read from the secret store, store directories, heartbeat. Measures model access from `host-b` | Executed probes of UC-13 |
| V05 | infra | V02, V04 | Lane services, request queue, verifier v0, the `verifier` App | A forged receipt on the staging mirror is refused |
| V06 | infra, forjar | V05 | Lane public keys into the key file by PR; branch protection requires `quorum/verified`; the `agents` App loses check and status write | Posting the check with the `agents` token fails (executed) |
| V07 | infra | V06 | RD-3 drill, recorded | The drill |
| V10 | infra | V04 | Deadman on `host-b` and the heartbeat back (UC-18) | Virtual-clock test, then the drill |
| V11 | infra | V04 | Break-glass shim (UC-19) | Static test: the file contains no `forjar` call; then the drill |
| V12 | infra | V05 | Staging mirror and the private-name scrub (UC-20) | A planted name blocks the push |

### 13.3 Phase 1

No row depends on W, M, `token_budget`, `model_server` or RDF shapes. Repo is forjar unless stated. prah's Rust file sizes are not measured, so each F row may be a short series; the count waits on I02.

| Id | Repo | Depends on | Lands | Red first |
|---|---|---|---|---|
| P01 | prah | none | `LICENSE-MIT`, `LICENSE-APACHE`, manifest licence field; a list of third-party code | A check that fails while the licence files are absent |
| P02 | prah | P01 | Freeze tag; provenance id recorded privately | The tag resolves; the tagged tree holds the licence files |
| I01 | infra | P02 | Policy files copied with source hashes | Byte-equal; secret scan |
| I02 | infra | none | Measurements: hook events and the fourth hook, verify N, how the session model can be read, managed settings and sudo, loop-state schema and history, file counts and fates, R-1 to R-7 | Each value is recorded with the command executed on the box |
| I04 | infra | none | Arbiter measurements: coverage per crate, kind of each receipt module, a word-boundary name pattern and a re-count | Same |
| L01 | forjar | track V | `forjar-hook` no-op shim and the latency bench (4.2) | Bench red above the budget |
| F01 | forjar | track V, P02 | Crate skeleton: manifest with `license.workspace`, `VENDORED.md` with a provenance id, token-pattern test, dependency-direction test | Provenance test red with no `VENDORED.md` |
| F02 | forjar | F01 | `lock`: slot cap, orchestrator singleton, stale lock | Property tests: over cap; two orchestrators on one path |
| F03 | forjar | F01 | Model gate as a pure function; the session model is an argument | Table tests on a policy fixture with invented names |
| F04a | forjar | F01 | Predicate: raw-text and schema rules of the store gate | Corruption corpus, one field at a time |
| F04b | forjar | F04a | Authors from commit trailers; lane qualification; three distinct models | The store gate's named mutations |
| F04c | forjar | F04b, V02 | Signature checking; the dependency decision | Forged, replayed, wrong-key, expired-key |
| F04d | forjar | F04c | Evidence floors; RD-2 | The 188 real receipts, differential |
| F05 | forjar | F04b | Receipt lint and trailer lint | Fixtures |
| F06 | forjar | L01, F02, I02 | Hook bodies with per-hook `on_error` and `timeout_ms`; report-only flag. The fourth hook only if I02 measured it | Sleeping-hook test; synthetic goldens |
| F07 | forjar | F01, I02 | `forjar agent verify`, strict parse; `HarnessApi` and a fake | `3/4 OK`, timeout, trailing text |
| F08 | forjar | I02 | Session-model reader. **Blocked** until I02 names a measured source | none yet |
| F09 | forjar | F01 | Andon clear rule (UC-17) | Self-clear refused |
| V08 | infra | F04d | Verifier v1: the Rust predicate built from the base commit, ANDed with the shell | A PR on the staging mirror that weakens the predicate is still judged by the base build |
| I05 | infra | F06 | Hook verdict parity: `forjar-hook` report-only beside prah on one host. Private goldens stay private | Parity over the shadow period |

Phase 1 exit: F01 to F07, F09 and V08 merged; verifier v1 live. prah is still live (12.4).

### 13.4 Track A

Section 5.2, after I04. A07 is the private-side shadow and cutover.

### 13.5 Phase 2, in outline

Ids are assigned when phase 2 is planned in detail. Count: not measured.

| Group | Waits for |
|---|---|
| Split `resource.rs`; types declaration-only, then spec structs: `harness`, `agent`, `roster`, `quorum`, `scheduler`, `agent_pool`, `loop`, `checkout`, `order_channel`, `api_budget` | W01, W02 |
| RDF mapping; shapes U01 to U17 | W10 to W12 |
| Session adapters and drift | W02 |
| Loops on the runner; `supervise`; spawn and restart | W13, W18 |
| Harness provider (managed settings render), host switch, then routing and quota from `forjar-agent` | F08; the budget source |
| Turn records, spool, ledger ingest, `token_budget` | W20; the G8 measurement |
| `model_server` for cheap work | measurement of the `apr` API |
| Merge-queue entry reads `quorum/verified` | M03, M05 |
| Replay tooling; canary and monitor wiring; example directory | W23 |

---

## 14. Companion amendments (PR S02)

All line numbers are the companion at `e7769ea` [R].

| Section | Says today | Amend to |
|---|---|---|
| 13, item 4 and item 5 | Name a real agent and real hosts | Invented names (B19) |
| 13.1, item 9 (line 944) | FJ-USF-001's "build waits until W and M ship" | The engine port, the verifier and the arbiter port start now; runner, RDF and merge-queue work wait for W and M (B03, B10, B12) |
| 16, heading and first paragraph (924-926) | "after W and M" | Same change |
| 16, harness row (930) | Names a real agent in its example | Invented name |
| 16, loop row (931) | "a P0 owner idle 3 minutes is nudged" | Reported idle to the scheduler; forjar never nudges (B20) |
| 16, API budget row | `service_identity` with a declared budget | Reference `api_budget` and role `verifier` (U08) |
| 18, first paragraph (982) | The harness is a separate repo, "not merged into forjar"; 189 receipts | The engine moves to `forjar-agent` (B04, B06); 188 at `0c53b2f` |
| 18, entry row (988) and line 304 | Receipt is `.quorum/<branch>.json`; valid if later commits only add the receipt file | The predicate input is the signed store form on the verifier host. Valid only when the head equals the signed `head_sha`; any push voids it. The branch file is evidence, committed before review |
| 18, contract row (989) | "the same predicate" | C-25 is UC-08 plus the required check `quorum/verified` |
| 18, who-merges row | Never a harness worker | Never an agent session; the `agents` App cannot write checks |
| 18, last row | The `agent` resource's harness is prah | prah until the phase 2 switch; then `forjar-agent` |
| 10.2, M03 | Entry test names the harness receipt | Entry reads `quorum/verified` |

The two receipt validity rules are reconciled by the entry row: one rule, strict head equality.

---

## 15. Review of this spec

| Item | Rule |
|---|---|
| Lanes | Three counted non-author lanes (B15). Each reads both parts and returns one verdict naming both part hashes |
| Size | Each part is under 45 KB; the earlier 98 KB text was refused by the panel [B] |
| Conflict | The author of rev 3 is Fable 5.2 (B21), and the store gate does not count a lane on a commit author's model [R: 159-163]. Ruled (Q1): for S01 and other spec-only PRs the counted lanes are Gemini, a Sonnet agent and an Opus agent; a Fable 5.2 read is an uncounted fourth |
| Order | V01 still merges before any receipt names Fable 5.2 as a lane; S01 no longer waits on it |
| Receipts | Lane receipts are bound to the head they read and are kept in the review store, not in this file |
| Bootstrap | Lane signatures do not exist yet. S01 is judged by today's gates. From `sig_floor` on, every PR needs signed verdicts |

---

## 16. Risks

1. **`host-b` is the root of trust.** Its compromise defeats every lane. It is one box; when it is down, nothing merges. The move to the serverless platform (B12) removes the single box, not the single root.
2. **Lanes can be persuaded.** A diff can carry text aimed at the reviewer model. Signatures prove who answered, not that the answer is right.
3. **Track A is very large.** 463 PRs by file count at 400 lines, at least 82 with verified moves (B10), each with three lane reviews. Elapsed time is not measured. Coverage of the moved code is not measured against the 95% floor.
4. **Two judges.** Shell and Rust are both kept. They can disagree; the differential test and the AND rule make a disagreement a refusal, which can block merges.
5. **Managed settings are unverified.** If hooks cannot be registered out of the agent's reach, UC-16's window is accepted risk.
6. **The fail-closed hooks can stop every session.** The shim is the only way out and only the owner can run it.
7. **The pin slows fixes** unless patch releases on the previous line are cut promptly. An override is a trust andon.
8. **The model gate cannot run in phase 1** until F08's source is measured.
9. **Phase 2 budget enforcement has no measured source** (G8). prah's archive date depends on it.
10. **Private names in ported tests.** The pattern over-counts and may also under-count. The scrub is only as good as the private list.
11. **Removing check write from the `agents` App** may break something agents do today. Current permissions are not measured (V06).
12. **The companion still carries fleet names on `main`** until S02. Q8.

---

## 17. Disposition of every defect

State: C = closed in the text; W = closed on paper as far as possible, waits on the named measurement or ruling.

| Id | How rev 3 closes it | Section | State |
|---|---|---|---|
| D01 | One file rebuilt on all rulings 16 to 16.4; body rewritten, no appended override tables | 0, all | C |
| D02 | Phase 1 is the crate plus the predicate; prah stays live; archive conditions stated | 0 B04, 12.4, 13.3 | C |
| D03 | Track V is ordered before every F and A code PR; v0 needs no ported code | 2.3, 3.5, 13.2 | C |
| D04 | Lane identity is a per-lane key and uid on `host-b`; lanes run off the author's session; U08 amended, U16 added | 3.2, 8 | C |
| D05 | Signed verdicts; store off the agent host with stated writers; in-tree store path removed | 3.3, 3.4, 6 | C |
| D06 | Sized series, crate layout, track stated | 5.1, 5.2, 2.3 | C |
| D07 | Name scrub runs on a private staging mirror; public CI checks token patterns only | 3.8 | C |
| D08 | Three lanes named; V01 adds Fable 5.2 by a base-judged PR; spec split in two parts. The author-model conflict needs a ruling | 15, 13.2 | C: ruled, B15 |
| D09 | Static owner-only shim with a drill | 4.4 | C |
| D10 | Superseded by B10 (move everything). Function is still used for the dedup map | 0, 5.6 | C |
| D11 | "Moves unchanged" withdrawn; 87 files split in the PR that moves them | 5.2 | C |
| D12 | The split label decides nothing here; a word-boundary pattern and a re-count are owed | 5.3, 13.3 I04 | W: I04 |
| D13 | Base-judging kept; Rust judge built from the base commit; "pass unchanged" dropped | 3.5, 3.6 | C |
| D14 | UC-08 is the conjunction of all store-gate rules, all gate E floors and the signature rules | 3.6, 9 | C |
| D15 | Local lane, quota fallback and coder pool removed from the example and sections; 0.1 #5 recorded as narrowed | 0 B08, 6 | C |
| D16 | Pool of five with a selection rule; satisfiability shown per author set | 6 | C |
| D17 | Sections 2 and 5 rewritten for `forjar-arbiter`; the auditor replaces the lost separation | 2.2, 5.7 | C |
| D18 | Pin as a field with a drift check, compatibility contract, hotfix path; the stale-fact claim corrected | 4.3, 5.4, 5.5 | C |
| D19 | Outage degrades to the spool; latency PR L01 precedes hook PRs with a proposed number | 4.2, 4.3 | C |
| D20 | `on_error` and `timeout_ms` per hook entry | 4.1, 6 | C |
| D21 | Per-agent andon; the loop continues | 4.3, 6, U05 | C |
| D22 | Registrations in a root-owned managed file; else UC-16 as accepted risk | 3.10 | W: I02 |
| D23 | Timestamp clause dropped; structural isolation of lane directories | 3.4 | C |
| D24 | forjar's allowlist is authored in forjar; nothing renders it | 3.6, 6 | C |
| D25 | Invented names only; fleet material is private | header, 6 | C |
| D26 | S02 with exact amendments; one receipt validity rule | 14 | C |
| D27 | Phase 1 adds no resource type; spec PRs are docs-only and exempt, stated | 13.1, 13.3 | C |
| D28 | F01 is standalone; F06 and F07 depend on I02; private goldens stay private | 13.3 | C |
| D29 | F03 is pure; the reader F08 is marked blocked | 7, 13.3 | W: I02 |
| D30 | `log_sink` tagged planned (W01); no `provider:` key in the example | 1.1, 6 | C |
| D31 | P01 adds licence files before the P02 tag; third-party code is listed first | 13.3 | W: P01 audit |
| D32 | Clear refused for any member of the andon's scope | 3.9, UC-17 | C |
| D33 | Deadman on `host-b` with a PR and a test | 5.7, UC-18, V10 | C |
| D34 | Fixture labelled synthetic; RD-1 to RD-3 can fail on real data | 9, 11 | C |
| D35 | Upper bound sized (64 files, 30,524 lines); each PR states its fixture lines | 5.3 | W: I04 |
| D36 | Five-crate layout stated; lock file and web target addressed. Coverage today is not measured | 5.1, 5.3 | W: I04 |
| D37 | Dedup map by function with one owner each | 5.6 | W: I04 for receipt kinds |
| D38 | 188 receipts; 823 lines | 1.1 | C |
| D39 | N22 and N23 exist; the question is closed | 0, 1.1 | C |
| D40 | No session residue, workspace paths or memory names | all | C |
| D41 | 17 numbered shapes, 22 node shapes | 8 | C |
| D42 | `sh:in` plus a derived override flag | 8 U14 | C |
| D43 | Reworded: rejected by a derived fact | 8 U02 | C |
| D44 | Window placeholder is 0 and fails validate | 6, 8 U13 | C |
| D45 | Hook count bound to the declared list | 8 U09 | C |
| D46 | Loop-state schema, N, binary on host, shared trace ids: each tagged not measured or corrected | 1.1, 1.2, 12.2 | C |
| D47 | `external:` block names every outside reference | 6 | C |
| D48 | No private hashes or file paths; totals only | 1.3, 3.8 | C |
| G1 | Scope cut by B04 and B05; phase 1 list | 13.3 | C |
| G2 | Off-host verifier, built first | 3.5, 13.2 | C |
| G3 | Small shim, per-hook timeout, latency PR first | 4.1, 4.2 | C |
| G4 | No local lane (B08) | 0, 6 | C |
| G5 | Start rule settled (B03) | 0 | C |
| G6 | Spool; assignment never stops for telemetry | 4.3 | C |
| G7 | One Rust predicate in `forjar-agent`; N22 and N23 already distinct | 3.5, 1.1 | C |
| G8 | Not enforced until a source is measured | 4.3, 13.5 | W: measurement |

Totals: 56 items. 48 closed. 8 waiting (D12, D22, D29, D31, D35, D36, D37, G8).

---

## 18. Open questions for the owner

All nine were ruled on 3 Dec 2026. The rulings are in 18.1 and are folded into section 0, which binds.

| # | Question | Recommendation |
|---|---|---|
| Q1 | B15 names Fable 5.2 as a review lane; B21 makes Fable 5.2 the author of rev 3. The base gate will not count that lane. Which third lane counts for S01? | Gemini, a Sonnet agent, and one more allowlisted non-author model (Opus or GPT-5). Fable 5.2 still reads the whole file as an uncounted fourth reading |
| Q2 | B08 says cheap work only. Rev 2 decision 5 also listed coding workers on small tickets. Are they removed too? | Yes, until a model passes the parity mark |
| Q3 | "Pinned to the previous release": the previous tag, or the newest patch of the previous minor line? | The previous minor line, newest patch. A hotfix is then one release |
| Q4 | May lanes run on `host-b`, each with its own model credential? The alternative is separate uids on `host-a`, which is only as strong as the agents' lack of sudo (not measured) | `host-b` |
| Q5 | Who clears an andon whose scope covers every agent (scheduler, verifier, roster)? | It clears itself from `host-b` when the condition is measured gone for two ticks. Break-glass andons: the owner |
| Q6 | Track A is 463 PRs at 400 lines. Allow a "verified move" class, up to 1,500 lines, when a tool proves the moved lines equal the tagged source and review covers only the split and the scrub? | Yes, for track A only |
| Q7 | May the shell judge ever be retired for the base-built Rust predicate? | Not in this spec. Keep both, ANDed |
| Q8 | The companion on `main` carries fleet names in its history. Scrub the text only, or also rewrite `main`? | Text only (S02). Rewriting `main` breaks every clone and the names are already public |
| Q9 | Signature checking in Rust needs a new dependency, or a call to OpenSSH. Which? | OpenSSH in verifier v0; a pure-Rust crate in F04c if it passes `cargo deny` |

### 18.1 Rulings on Q1 to Q9 and after (3 Dec 2026, to 09:26 Madrid)

| # | Ruling | In section 0 |
|---|---|---|
| Q1 | Counted lanes for spec-only PRs: Gemini, a Sonnet agent, an Opus agent | B15 |
| Q2 | Local coding workers are removed until a model passes the parity mark | B08 |
| Q3 | The pin is the newest patch of the previous minor line | B09 |
| Q4 | Review lanes run on `host-b`, each with its own uid, key and model credential | B12 |
| Q5 | An all-agent andon self-clears from `host-b` after two clean ticks; break-glass andons only the owner clears | B22 |
| Q6 | A verified-move class up to 1,500 lines, track A only | B10 |
| Q7 | The shell judge is kept; shell and Rust both run, ANDed | B22 |
| Q8 | The companion is scrubbed in text only; `main` is not rewritten | B22 |
| Q9 | OpenSSH signature check in verifier v0; a pure-Rust crate later if it passes `cargo deny` | B22 |
| Verifier | `host-b` is a locked cloud instance with no login path, not a lab box | B12 |
| Lane keys | One managed, sign-only key per lane; no key files | B12, 3.2 |
| Lane models | Pay-per-token API credentials in the secret store, placed by the owner | B12, 3.2 |
| `prah` | The name is public | B22 |

No open questions remain.
