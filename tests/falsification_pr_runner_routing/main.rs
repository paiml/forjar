//! ORDER 146 / #1549: the PR runner routing check, judged on PARSED workflow documents.
//!
//! Every `.github/workflows/*.yml` and `*.yaml` is parsed (serde_yaml_ng) before anything is judged:
//!  (1) PR-triggered = the `on:` value (string, list or map) names `pull_request` or
//!      `pull_request_target`. A file a PR-triggered workflow calls locally (`uses: ./...`) is judged
//!      in that same PR context.
//!  (2) A job whose parsed `if:` is exactly `github.event_name != 'pull_request'` (after the
//!      `${{ }}` and whitespace normalisation) is exempt, never in a pull_request_target context.
//!  (3) runs-on may name clean-room only inside the exact guard arm
//!      `(github.event_name != 'pull_request' && fromJSON('[...]'))`, never in pull_request_target.
//!      Every other expression must be a chain of value arms, each ending in a literal `fromJSON`
//!      that does not name clean-room; anything else (matrix, bare strings, non-literal) is red.
//!  (4) The sovereign-ci caller in ci.yml pins every `runs_on` to the clean-room literal.
//!  (5) release.yml keeps clean-room runner lines per job (minima in check.rs).
//!  (6) Cannot judge = red: parse error, duplicate key, YAML tag, merge key, unknown `on:` shape,
//!      a non-mapping jobs section, a runs-on value that is not a string or a sequence or a map.
//!
//! tests/ci-pr-runner-routing.sh is a thin wrapper over these tests.

mod check;
mod expr;
mod t_fixtures;
mod t_real;
