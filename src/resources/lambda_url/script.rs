//! Script generators for `lambda_url` (W08d, Refs #1621, Refs #1636).
//!
//! - `check_script`: exit 0 on match (or absent when `state: absent`), exit 1 on drift/absence,
//!   exit 3 on any refusal or AWS CLI error (never exit 2, which `forjar check` treats as skip).
//! - `apply_script`: idempotent create/update/delete; `NONE` auth also grants public
//!   `lambda:InvokeFunctionUrl` permission idempotently (tolerating `ResourceConflictException`).
//! - `state_query_script`: read-only observed state for BLAKE3 hashing; exits 3 on read error.

use super::{spec_of, LambdaUrl, PUBLIC_URL_STATEMENT_ID};
use crate::core::shell_escape::sh_squote;
use crate::core::types::{Resource, UrlAuth};
use crate::resources::verdict;

/// Exact AWS Lambda error token for a missing function or URL config; matched via `grep -Fq`.
const NOT_FOUND: &str = "(ResourceNotFoundException)";
/// Exact AWS Lambda error token when a permission statement already exists; matched via `grep -Fq`.
const CONFLICT: &str = "(ResourceConflictException)";
/// JMESPath query returning `[AuthType, FunctionUrl]` as one tab-separated row.
const URL_CONFIG_QUERY: &str = "[AuthType,FunctionUrl]";

/// Common shell prelude: locale/UTC pinning, temp workspace with EXIT/signal cleanup,
/// and isolated error helpers (never sharing a line with declared values so the I8
/// line-scoped linter sees only internal mktemp variables).
const PRELUDE_HELPERS: &str = r#"LC_ALL=C; export LC_ALL
TZ=UTC; export TZ
work="$(mktemp -d)" || { echo 'mktemp-failed' >&2; exit 3; }
errf="$work/err"
cleanup() {
  rm -rf "${work:?}"
}
trap cleanup EXIT
trap 'cleanup; exit 130' INT
trap 'cleanup; exit 143' TERM
show_err() {
  cat "$errf" >&2
}
die() {
  echo "$1" >&2
  exit 3
}
"#;

/// Refused declaration: exit 3 (never 0, never 2 which `forjar check` counts as a passing skip,
/// and distinct from 1 which means drift).
fn reject(msg: &str) -> String {
    format!("echo {} >&2; exit 3", sh_squote(&format!("REFUSED: {msg}")))
}

fn qualifier_flag(s: &LambdaUrl) -> String {
    match &s.qualifier {
        Some(q) => format!(" --qualifier {}", sh_squote(q)),
        None => String::new(),
    }
}

fn target_label(s: &LambdaUrl) -> String {
    match &s.qualifier {
        Some(q) => format!("{}:{q}", s.function),
        None => s.function.clone(),
    }
}

/// Read-only AWS query for the function URL config. Sets `have=yes`, `live_auth`, `live_url`
/// on success; `have=no` ONLY on `(ResourceNotFoundException)`; exits 3 on any other error
/// or malformed output.
fn aws_read_snippet(s: &LambdaUrl) -> String {
    format!(
        "if aws_cfg=\"$(aws lambda get-function-url-config --function-name {fn_q}{qual} --region {region_q} --query {query_q} --output text 2>\"$errf\")\"; then\n  \
         set -f\n  \
         set -- $aws_cfg\n  \
         set +f\n  \
         if [ \"$#\" -ne 2 ]; then\n    \
         die 'lambda-url-config-malformed'\n  \
         fi\n  \
         live_auth=\"$1\"\n  \
         live_url=\"$2\"\n  \
         have=yes\n\
         else\n  \
         if grep -Fq '{NOT_FOUND}' \"$errf\"; then\n    \
         have=no\n  \
         else\n    \
         show_err\n    \
         die 'lambda-url-lookup-failed'\n  \
         fi\n\
         fi\n",
        fn_q = sh_squote(&s.function),
        qual = qualifier_flag(s),
        region_q = sh_squote(&s.region),
        query_q = sh_squote(URL_CONFIG_QUERY),
    )
}

/// Read-only AWS query for the public invoke permission statement (`NONE` auth only).
/// Sets `have_perm=yes` when `PUBLIC_URL_STATEMENT_ID` is present in `get-policy`,
/// `have_perm=no` when absent or `(ResourceNotFoundException)`, and exits 3 on any other error.
fn aws_policy_check_snippet(s: &LambdaUrl) -> String {
    if s.auth != UrlAuth::None {
        return String::new();
    }
    format!(
        "if pol_out=\"$(aws lambda get-policy --function-name {fn_q}{qual} --region {region_q} --output text 2>\"$errf\")\"; then\n  \
         if printf '%s\\n' \"$pol_out\" | grep -Fq {sid_q}; then\n    \
         have_perm=yes\n  \
         else\n    \
         have_perm=no\n  \
         fi\n\
         else\n  \
         if grep -Fq '{NOT_FOUND}' \"$errf\"; then\n    \
         have_perm=no\n  \
         else\n    \
         show_err\n    \
         die 'get-policy-failed'\n  \
         fi\n\
         fi\n",
        fn_q = sh_squote(&s.function),
        qual = qualifier_flag(s),
        region_q = sh_squote(&s.region),
        sid_q = sh_squote(PUBLIC_URL_STATEMENT_ID),
    )
}

/// Idempotent `add-permission` snippet for `NONE`-authenticated function URLs.
/// Empty when `url_auth` is `AWS_IAM`.
fn public_permission_snippet(s: &LambdaUrl) -> String {
    if s.auth != UrlAuth::None {
        return String::new();
    }
    format!(
        "if ! aws lambda add-permission --function-name {fn_q}{qual} \
         --statement-id {sid_q} --action 'lambda:InvokeFunctionUrl' --principal '*' \
         --function-url-auth-type 'NONE' --region {region_q} >/dev/null 2>\"$errf\"; then\n  \
         if ! grep -Fq '{CONFLICT}' \"$errf\"; then\n    \
         show_err\n    \
         die 'add-permission-failed'\n  \
         fi\n\
         fi\n",
        fn_q = sh_squote(&s.function),
        qual = qualifier_flag(s),
        sid_q = sh_squote(PUBLIC_URL_STATEMENT_ID),
        region_q = sh_squote(&s.region),
    )
}

/// Read-only check of a `lambda_url` declaration against live AWS state.
pub fn check_script(resource: &Resource) -> String {
    let s = match spec_of(resource) {
        Ok(s) => s,
        Err(e) => return reject(&e.to_string()),
    };
    let label = target_label(&s);
    if s.absent {
        return format!(
            "{PRELUDE_HELPERS}{}\
             if [ \"$have\" = no ]; then\n  \
             echo {absent_q}\n\
             else\n  \
             echo {present_q}\n  \
             exit 1\n\
             fi\n",
            aws_read_snippet(&s),
            absent_q = sh_squote(&format!("lambda-url-absent:{label}")),
            present_q = sh_squote(&format!("lambda-url-present:{label}")),
        );
    }
    let mut assertions = vec![verdict::assert_that(
        &format!("[ \"$live_auth\" = {} ]", sh_squote(s.auth.as_aws())),
        &format!("lambda-url-auth-match:{label}"),
        &format!("lambda-url-auth-drift:{label}"),
    )];
    if s.auth == UrlAuth::None {
        assertions.push(verdict::assert_that(
            "[ \"$have_perm\" = yes ]",
            &format!("lambda-url-public-perm-match:{label}"),
            &format!("lambda-url-public-perm-missing:{label}"),
        ));
    }
    format!(
        "{PRELUDE_HELPERS}{}\
         if [ \"$have\" = no ]; then\n  \
         echo {absent_q}\n  \
         exit 1\n\
         fi\n\
         {}\
         {}\n",
        aws_read_snippet(&s),
        aws_policy_check_snippet(&s),
        verdict::check_script_from(&assertions),
        absent_q = sh_squote(&format!("lambda-url-absent:{label}")),
    )
}

/// Converge `state: absent` by deleting the function URL config if present.
fn delete_script(s: &LambdaUrl) -> String {
    let label = target_label(s);
    format!(
        "{PRELUDE_HELPERS}{}\
         if [ \"$have\" = no ]; then\n  \
         echo {absent_q}\n\
         else\n  \
         if aws lambda delete-function-url-config --function-name {fn_q}{qual} --region {region_q} >/dev/null 2>\"$errf\"; then\n    \
         echo {deleted_q}\n  \
         elif grep -Fq '{NOT_FOUND}' \"$errf\"; then\n    \
         echo {absent_q}\n  \
         else\n    \
         show_err\n    \
         die 'delete-function-url-config-failed'\n  \
         fi\n\
         fi\n",
        aws_read_snippet(s),
        fn_q = sh_squote(&s.function),
        qual = qualifier_flag(s),
        region_q = sh_squote(&s.region),
        absent_q = sh_squote(&format!("lambda-url-absent:{label}")),
        deleted_q = sh_squote(&format!("lambda-url-deleted:{label}")),
    )
}

/// Converge a `lambda_url` resource: create when absent, update when auth drifted,
/// no-op with zero writes when already converged, or delete when `state: absent`.
pub fn apply_script(resource: &Resource) -> String {
    let s = match spec_of(resource) {
        Ok(s) => s,
        Err(e) => return reject(&e.to_string()),
    };
    if s.absent {
        return delete_script(&s);
    }
    let label = target_label(&s);
    let perm = public_permission_snippet(&s);
    let unchanged_branch = if s.auth == UrlAuth::None {
        format!(
            "{}\
             if [ \"$have_perm\" = no ]; then\n  \
             {perm}\
             echo {updated_q}\n\
             else\n  \
             echo {unchanged_q}\n\
             fi\n",
            aws_policy_check_snippet(&s),
            updated_q = sh_squote(&format!("lambda-url-updated:{label}")),
            unchanged_q = sh_squote(&format!("lambda-url-unchanged:{label}")),
        )
    } else {
        format!(
            "echo {}\n",
            sh_squote(&format!("lambda-url-unchanged:{label}"))
        )
    };
    format!(
        "{PRELUDE_HELPERS}{}\
         if [ \"$have\" = no ]; then\n  \
         aws lambda create-function-url-config --function-name {fn_q}{qual} --auth-type {auth_q} --region {region_q} >/dev/null 2>\"$errf\" \
         || {{ show_err; die 'create-function-url-config-failed'; }}\n  \
         {perm}\
         echo {created_q}\n\
         elif [ \"$live_auth\" != {auth_q} ]; then\n  \
         aws lambda update-function-url-config --function-name {fn_q}{qual} --auth-type {auth_q} --region {region_q} >/dev/null 2>\"$errf\" \
         || {{ show_err; die 'update-function-url-config-failed'; }}\n  \
         {perm}\
         echo {updated_q}\n\
         else\n\
         {unchanged_branch}\
         fi\n",
        aws_read_snippet(&s),
        fn_q = sh_squote(&s.function),
        qual = qualifier_flag(&s),
        auth_q = sh_squote(s.auth.as_aws()),
        region_q = sh_squote(&s.region),
        created_q = sh_squote(&format!("lambda-url-created:{label}")),
        updated_q = sh_squote(&format!("lambda-url-updated:{label}")),
    )
}

/// Read-only observed state of the function URL for BLAKE3 state hashing.
/// Prints `present=no` on `ResourceNotFoundException` (exit 0), or `present=yes` with
/// `auth_type` and `url` (exit 0). Any other read failure exits 3 with empty stdout.
pub fn state_query_script(resource: &Resource) -> String {
    let s = match spec_of(resource) {
        Ok(s) => s,
        Err(e) => return reject(&e.to_string()),
    };
    let qual_val = s.qualifier.as_deref().unwrap_or("none");
    format!(
        "{PRELUDE_HELPERS}{}\
         if [ \"$have\" = no ]; then\n  \
         printf 'function=%s qualifier=%s present=no\\n' {fn_q} {qual_q}\n\
         else\n  \
         printf 'function=%s qualifier=%s present=yes auth_type=%s url=%s\\n' {fn_q} {qual_q} \"$live_auth\" \"$live_url\"\n\
         fi\n",
        aws_read_snippet(&s),
        fn_q = sh_squote(&s.function),
        qual_q = sh_squote(qual_val),
    )
}
