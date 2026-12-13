# FJ-USF-001 arbiter fate: summary (section 17) and appendix A

Issue #1583, parent #1582. Source spec: `docs/specifications/FJ-USF-001.md`
(rev 3, which supersedes rev 2). Every figure below is copied from a line of that spec, or from
a file named in its row. Figures the spec marks `[B]` (brief) or `not measured`
keep that mark here. Nothing in this section was re-measured.

## 17. Arbiter fate summary

### 17.1 Status

- The rev 3 pull request that was to carry this table, #1584, was closed on
  2026-12-03 with no commits. Its recorded head is the rev 2 commit `3be4131`.
  No ref in the repository holds the per-file table.
- `crates/forjar-arbiter/VENDORED.md` names #1584 as the home of this fate table.
  That pointer stays stale after this file lands: #1584 is closed, and the
  appendix it names is not in this file. `VENDORED.md` needs its own edit.
- Appendix A is not in this file. See Appendix A below.

### 17.2 Measured totals

Source: spec section 1.3, measured on 3 Dec with `wc -l` on the private tree
(marked `[B]`; not re-measured here).

| Slice | Rust files | Lines |
|---|---:|---:|
| Daemon and CLI crate | 223 | 104,738 |
| Decision core crate | 18 | 6,850 |
| Batch crate | 27 | 3,732 |
| Metrics crate | 1 | 182 |
| Monitor web crate | 4 | 932 |
| All Rust | 273 | 116,434 |
| Non-Rust that moves | | 6,192 |
| Moves | | 122,626 |
| Stays private | | 13,574 |
| Total | 1,133 files | 136,200 |

Checked here: the rows add up. 116,434 + 6,192 = 122,626; 122,626 + 13,574 = 136,200;
223 + 18 + 27 + 1 + 4 = 273.

Other spec figures (section 1.3 and 5.2): 87 Rust files are over 500 lines
(76,838 lines). Test files are 91 (35,817 lines). 64 of those (30,524 lines, an
upper bound) name private fixtures.

### 17.3 Licence

- Arbiter licence: `MIT OR Apache-2.0`, matching forjar. No relicence is needed.
  Checked: `Cargo.toml` line 25 on `main` and `crates/forjar-arbiter/Cargo.toml`
  line 5 on `main` both read `MIT OR Apache-2.0`.
- Spec basis: B07 (`forjar-agent` is `MIT OR Apache-2.0`) and section 1.3 (`[B]`).

### 17.4 Move rule

Taken from rulings B09, B10, B19 and sections 5.1 and 5.3.

1. Every arbiter crate moves to forjar (B10). The engine is public. Configuration
   (roster, priorities, trust policy) stays in the private config repo (B09).
2. Layout (5.1): `forjar-arbiter-core`, `forjar-arbiter-batch`,
   `forjar-arbiter-metrics`, `forjar-arbiter` (daemon and CLI, split under 500
   lines), `forjar-arbiter-web`.
3. Dependency direction: `forjar-arbiter*` may depend on `forjar-agent`, never the
   reverse (5.1). Spec says a `cargo metadata` test asserts this. Not checked here:
   no such test exists in this tree.
4. Fixtures with private names are replaced by neutral ones written by hand in the
   PR that moves each test (5.3). Private fixtures never move.
5. Each file over 500 lines is split in the PR that moves it (5.2).
6. Verified-move PRs of up to 1,500 lines are allowed for track A only (Q6, B10).

### 17.5 Port order

From section 5.2. Each series waits for its gate.

| Series | Content | Waits for |
|---|---|---|
| A00 | Empty crates, `VENDORED.md`, token-pattern test, dependency-direction test | Verifier gate V |
| A01 | Core | A00 and a review verdict on the spec |
| A02 | Batch | A01 |
| A03 | Metrics | A00 |
| A04 | Daemon and CLI, in dependency order | A01 to A03, and the matching forjar-agent PR for each dedup row |
| A05 | Web view and its end-to-end tests | A04 |
| A06 | Manifests, verb files, small neutral fixtures | The code they serve |
| A07 | Shadow and cutover (private repo) | All of the above |

PR counts (file-rounded at 400 lines): 467 listed, floor 307 by lines. With
1,500-line verified moves the floor is 82 (122,626 / 1,500). The per-series recount
by file is not measured.

### 17.6 Not checked

- Per-file lines and the 76,838-line over-500 sum (quoted from the spec, not re-summed).
- Arbiter line coverage (spec: not measured, section 1.3).
- Elapsed time and merge rate per series (spec: not measured, section 5.2).
- The `cargo metadata` dependency-direction test (spec 5.1; absent here).

## Appendix A: per-file table

Not in this repository, and not reproduced here. Ruling B19 says the per-file
arbiter table lives in the private config repo, and this public file uses invented
names. The spec counts 339 rows (section 1.3, `[B]`).

- Row count: not checked (no row list was available to this change).
- Fate per row (`forjar-arbiter`, `split`, `infra config`): not checked.
- Each row has a ticket: not checked.

So the done criterion of #1583 ("each appendix row has a ticket or a fate that
matches the port order") is not met by this file. It needs the private table and
a review of it against the port order in 17.5.
