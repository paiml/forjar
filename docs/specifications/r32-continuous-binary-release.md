# R32: continuous binary release from green main

Status: spec. Tracks #1728. Part of paiml/forjar#1081 (release pipeline master).

Source: arbiter-cop R31/R32 (2026-12-04T20:11:04Z): continuous binary release from the latest GREEN main. A GitHub pre-release is published at once, and it is promoted only when the clean-room smoke passes. Never tag a red main. Never delete or re-tag.

Reading used: "LR" = the R32 continuous-binary release loop. If arbiter-cop meant another LR spec, this document is re-scoped.

## Testable rows

| # | Row | Test |
|---|-----|------|
| 1 | Trigger: a green main commit starts a build after a 10 min debounce. A burst of merges resets the debounce. The build runs at most once per 30 min. | Replay a merge burst of N commits within 10 min: exactly one build starts, at the last commit + 10 min. Two green commits 5 min apart within one 30 min window: one build. |
| 2 | Output: a pre-release tagged `build-<sha>` with per-target `tar.gz` and `sha256`. Never a bare tag. | The release for `build-<sha>` is `prerelease: true`; every target has a `.tar.gz` and a matching `.sha256`. No tag without the `build-` prefix. |
| 3 | Promote: the pre-release becomes a release only after the clean-room `cargo install` plus `--version` smoke passes on that tag's commit. | Promotion job depends on the smoke job for the same SHA. A missing or failed smoke leaves `prerelease: true`. |
| 4 | Refuse: a red main produces no tag and no release. No delete and no re-tag. | Workflow on a red-main SHA exits before tagging. The workflow contains no `git tag -d`, `git push --delete`, or `gh release delete`. |
| 5 | Failure: a failed clean-room smoke leaves the pre-release unpromoted and posts to ESCALATIONS. | Forced smoke failure: release stays a pre-release, and the escalation step writes a line to ESCALATIONS.md. |

## Blockers

- No `build-*` workflow exists yet. The workflow PR follows this spec.
- A new release-path workflow needs a PR plus non-author sign-off.

## Owner

forjar-cop. The workflow PR follows this spec.
