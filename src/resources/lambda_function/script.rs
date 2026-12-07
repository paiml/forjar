//! Script generators for `lambda_function` check and state query (W08b #1659).
//!
//! `check_script` builds the static musl binary, checks its ELF header/program headers/dynamic
//! section before zipping, packages a deterministic `bootstrap` zip, computes its base64
//! SHA-256 (`CodeSha256`), and compares it plus runtime/handler/arch/role/memory/timeout/tracing
//! against the live function at `lambda_alias`. `state_query_script` performs the same AWS reads
//! and prints them in canonical form. `apply_script` lives in `apply.rs` (W08c #1660).

use super::artifact::{build_and_package_snippet, PRELUDE_HELPERS};
use super::{spec_of, LambdaFunction, HANDLER, RUNTIME, TRACING};
use crate::core::shell_escape::sh_squote;
use crate::core::types::Resource;
use crate::resources::verdict;

/// JMESPath query returning the 8 observed configuration fields as one tab-separated row.
pub(super) const CONFIG_QUERY: &str =
    "[CodeSha256,Runtime,Handler,Architectures[0],Role,MemorySize,Timeout,TracingConfig.Mode]";

/// Refused declaration: exit 3 (never 0, never 2 which `forjar check` counts as a passing skip,
/// and distinct from 1 which means drift).
pub(super) fn reject(msg: &str) -> String {
    format!("echo {} >&2; exit 3", sh_squote(&format!("REFUSED: {msg}")))
}

/// Read-only AWS query at `lambda_alias`. Sets `have=yes` and the 8 `live_*` variables on
/// success, `have=no` ONLY on `ResourceNotFoundException`, and exits 3 on any other failure
/// or malformed row (a failed read is an error, never "absent").
fn aws_read_snippet(s: &LambdaFunction) -> String {
    format!(
        "if aws_cfg=\"$(aws lambda get-function-configuration --function-name {fn_q} --qualifier {alias_q} --region {region_q} --query {query_q} --output text 2>\"$errf\")\"; then\n  \
         set -f\n  \
         set -- $aws_cfg\n  \
         set +f\n  \
         if [ \"$#\" -ne 8 ]; then\n    \
         die 'lambda-config-malformed'\n  \
         fi\n  \
         live_sha=\"$1\"\n  \
         live_runtime=\"$2\"\n  \
         live_handler=\"$3\"\n  \
         live_arch=\"$4\"\n  \
         live_role=\"$5\"\n  \
         live_memory=\"$6\"\n  \
         live_timeout=\"$7\"\n  \
         live_tracing=\"$8\"\n  \
         have=yes\n\
         else\n  \
         if grep -q '(ResourceNotFoundException)' \"$errf\"; then\n    \
         have=no\n  \
         else\n    \
         show_err\n    \
         die 'lambda-lookup-failed'\n  \
         fi\n\
         fi\n",
        fn_q = sh_squote(&s.function),
        alias_q = sh_squote(&s.alias),
        region_q = sh_squote(&s.region),
        query_q = sh_squote(CONFIG_QUERY),
    )
}

/// Eight drift assertions comparing live AWS state against the local artifact and declaration.
fn config_assertions(s: &LambdaFunction) -> Vec<String> {
    let f = &s.function;
    vec![
        verdict::assert_that(
            "[ \"$live_sha\" = \"$local_sha\" ]",
            &format!("lambda-code-match:{f}"),
            &format!("lambda-code-drift:{f}"),
        ),
        verdict::assert_that(
            &format!("[ \"$live_runtime\" = {} ]", sh_squote(RUNTIME)),
            &format!("lambda-runtime-match:{f}"),
            &format!("lambda-runtime-drift:{f}"),
        ),
        verdict::assert_that(
            &format!("[ \"$live_handler\" = {} ]", sh_squote(HANDLER)),
            &format!("lambda-handler-match:{f}"),
            &format!("lambda-handler-drift:{f}"),
        ),
        verdict::assert_that(
            &format!("[ \"$live_arch\" = {} ]", sh_squote(&s.arch)),
            &format!("lambda-arch-match:{f}"),
            &format!("lambda-arch-drift:{f}"),
        ),
        verdict::assert_that(
            &format!("[ \"$live_role\" = {} ]", sh_squote(&s.role)),
            &format!("lambda-role-match:{f}"),
            &format!("lambda-role-drift:{f}"),
        ),
        verdict::assert_that(
            &format!("[ \"$live_memory\" = '{}' ]", s.memory),
            &format!("lambda-memory-match:{f}"),
            &format!("lambda-memory-drift:{f}"),
        ),
        verdict::assert_that(
            &format!("[ \"$live_timeout\" = '{}' ]", s.timeout),
            &format!("lambda-timeout-match:{f}"),
            &format!("lambda-timeout-drift:{f}"),
        ),
        verdict::assert_that(
            &format!("[ \"$live_tracing\" = {} ]", sh_squote(TRACING)),
            &format!("lambda-tracing-match:{f}"),
            &format!("lambda-tracing-drift:{f}"),
        ),
    ]
}

/// Check `state: absent`: exit 0 when function is absent (`ResourceNotFoundException`),
/// exit 1 when still present, exit 3 on any other AWS error.
fn check_absent_script(s: &LambdaFunction) -> String {
    format!(
        "{PRELUDE_HELPERS}\
         if aws lambda get-function-configuration --function-name {fn_q} --region {region_q} \
         --query FunctionName --output text >/dev/null 2>\"$errf\"; then\n  \
         echo {drift}\n  \
         exit 1\n\
         else\n  \
         if grep -q '(ResourceNotFoundException)' \"$errf\"; then\n    \
         echo {ok}\n    \
         exit 0\n  \
         else\n    \
         show_err\n    \
         die 'lambda-lookup-failed'\n  \
         fi\n\
         fi\n",
        fn_q = sh_squote(&s.function),
        region_q = sh_squote(&s.region),
        drift = sh_squote(&format!("lambda-present-drift:{}", s.function)),
        ok = sh_squote(&format!("lambda-absent:{}", s.function)),
    )
}

/// Build the static artifact, verify ELF + deterministic zip + base64 SHA-256, and compare
/// against AWS Lambda at `lambda_alias`. Exit 0 on full match, 1 on absent/drift, 3 on any
/// refusal, build/ELF/zip failure, or AWS lookup error (never exit 2).
pub fn check_script(resource: &Resource) -> String {
    let s = match spec_of(resource) {
        Ok(s) => s,
        Err(e) => return reject(&e.to_string()),
    };
    if s.absent {
        return check_absent_script(&s);
    }
    let absent_marker = sh_squote(&format!("lambda-absent:{}:{}", s.function, s.alias));
    format!(
        "{PRELUDE_HELPERS}{}{}\
         if [ \"$have\" = no ]; then\n  \
         echo {absent_marker}\n  \
         exit 1\n\
         fi\n\
         {}\n",
        build_and_package_snippet(&s),
        aws_read_snippet(&s),
        verdict::check_script_from(&config_assertions(&s)),
    )
}

/// Read-only observed state of the function at `lambda_alias` for BLAKE3 state hashing.
/// Prints `present=no` on `ResourceNotFoundException` (exit 0), or all 8 live fields on
/// `present=yes` (exit 0). Any other read failure exits 3 and prints nothing to stdout.
pub fn state_query_script(resource: &Resource) -> String {
    let s = match spec_of(resource) {
        Ok(s) => s,
        Err(e) => return reject(&e.to_string()),
    };
    format!(
        "{PRELUDE_HELPERS}{}\
         if [ \"$have\" = no ]; then\n  \
         printf 'function=%s alias=%s present=no\\n' {fn_q} {alias_q}\n\
         else\n  \
         printf 'function=%s alias=%s present=yes code_sha256=%s runtime=%s handler=%s arch=%s role=%s memory=%s timeout=%s tracing=%s\\n' \
         {fn_q} {alias_q} \"$live_sha\" \"$live_runtime\" \"$live_handler\" \"$live_arch\" \"$live_role\" \"$live_memory\" \"$live_timeout\" \"$live_tracing\"\n\
         fi\n",
        aws_read_snippet(&s),
        fn_q = sh_squote(&s.function),
        alias_q = sh_squote(&s.alias),
    )
}
