//! ORDER 146: pull_request jobs run on the general pool; release, tag, publish and sign jobs
//! keep clean-room. Decided on parsed YAML (serde-saphyr's event parser), never on lines.
//!
//! Rules
//! - a job of a pull_request workflow (skipped only when its `if:` excludes the event) cannot
//!   reach clean-room on any PR event the workflow lists (`pull_request`, `pull_request_target`),
//!   each evaluated with its own `github.event_name`. The model binds that one context and nothing
//!   else. A comparison that reads any other context (`vars.*`, `inputs.*`, `secrets.*`, `env.*`,
//!   ...) is an UNKNOWN BOOLEAN: every outcome (true and false) is explored, and every resulting
//!   label set is checked. REFUSED: an unknown value that becomes a label or a runs-on result
//!   (`vars.RUNNER || fromJSON(...)`), or an unknown used in a way that cannot be split into
//!   true/false. String `==` is case-insensitive, mixed-type coercion is modelled for null,
//!   booleans and '', and any comparison the model cannot decide is refused;
//! - a job that a pull_request run sends to a pool keeps clean-room on push (gate-light seats
//!   excepted), so the move is for pull_request events only;
//! - a pull_request call to sovereign-ci.yml passes its runner input without clean-room, except
//!   `SIGNING_CALLERS`: its provenance job signs on that input, so it stays on clean-room;
//! - the release, tag, publish and sign jobs in `RELEASE_JOBS` keep clean-room on push;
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
//! mutation: change `tier2` to `clean-room` in lint.yml's clippy `runs-on` -> the lint test is RED.

use serde_saphyr::granit_parser::{Event, Parser};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

mod checker;
mod expr;
mod fixtures;
mod matrix;
mod parse;
mod tests_a;
mod tests_b;

pub(crate) use checker::*;
pub(crate) use expr::*;
pub(crate) use fixtures::*;
pub(crate) use matrix::*;
pub(crate) use parse::*;
