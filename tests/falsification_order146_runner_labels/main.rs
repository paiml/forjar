//! Release, tag, publish and sign jobs keep clean-room. Decided on parsed YAML (serde-saphyr's
//! event parser), never on lines. The PR-routing half of ORDER 146 (pull_request jobs off
//! clean-room) was reverted in #1664 and is not checked here; the rules below are the kept half.
//!
//! Rules
//! - a job of a pull_request or pull_request_target workflow is checked for each of those events
//!   on its own, except that its PR-routing check is skipped when its `if:` provably excludes PR
//!   events (`if_excludes_pr`: `github.event_name != 'pull_request'` as the whole `if:` or its first
//!   top-level `&&` conjunct, no top-level `||`, balanced parentheses) on a workflow with no
//!   pull_request_target trigger. The allowlist and release checks ignore `if:` entirely. A job
//!   is refused when its `runs-on` cannot be checked (anchors, tags, null labels, unevaluable
//!   expressions, a non-whole `${{`, an empty label set);
//! - a pull_request call to sovereign-ci.yml passes its runner input without clean-room, except
//!   `SIGNING_CALLERS`: its provenance job signs on that input, so it stays on clean-room;
//! - the release, tag, publish and sign jobs in `RELEASE_JOBS` keep clean-room on push, except a
//!   macOS leg of a BUILD job (`BUILD_LEGS`) may run on the macOS host;
//! - a local reusable callee is followed; a remote one must be in `REMOTE_REUSABLE_ALLOWLIST`;
//! - duplicate keys (exact everywhere; case-insensitive at a schema position only), every `<<`
//!   merge key, a schema key in another case at a schema position (root, `on`, each trigger, each
//!   job, a job's `strategy`, each step), a routing key (`runs-on`, `runs_on`, `uses`) in another
//!   case anywhere, two workflow files whose names differ only by case, anchors, aliases and tags
//!   on `runs-on` or `with`, a null `runs-on` in any spelling, a scalar `runs-on` (one label, never
//!   split), an expression the checker cannot evaluate, a missing release job, a parse error and an
//!   unreadable entry all FAIL. User data (job IDs, matrix dimensions, secrets, inputs, env) may
//!   spell any key in any case.
//!
//! mutation: make `check_release` skip its clean-room test (`if !darwin && !labels...` -> `if false`) -> the release tests are RED.

use serde_saphyr::granit_parser::{Event, Parser};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

mod checker;
mod eval;
mod expr;
mod fixtures;
mod parse;
mod tests_a;
mod tests_b;
mod tests_c;
mod tests_pr;

pub(crate) use checker::*;
pub(crate) use eval::*;
pub(crate) use expr::*;
pub(crate) use fixtures::*;
pub(crate) use parse::*;
