//! W08c (#1660): `lambda_function` apply — publish immutable version and move alias LAST.
//!
//! Builds and verifies the static musl artifact before any AWS write, converges absent
//! (`create-function --publish` -> wait active -> `create-alias`) and present
//! (`update-function-configuration` -> wait updated -> `update-function-code --publish` ->
//! wait updated -> verify published `CodeSha256 == local_sha` -> `update-alias` LAST) states,
//! and supports `state: absent` (`delete-function`, idempotent on `ResourceNotFoundException`).

use std::collections::BTreeMap;

use super::artifact::{build_and_package_snippet, PRELUDE_HELPERS};
use super::script::{reject, CONFIG_QUERY};
use super::{spec_of, LambdaFunction, HANDLER, RUNTIME, TRACING};
use crate::core::shell_escape::sh_squote;
use crate::core::types::Resource;

/// Serialize `lambda_env` as the AWS Lambda `--environment` JSON payload `{"Variables":{...}}`.
/// `BTreeMap` guarantees deterministic key order and `serde_json` escapes all special chars.
fn env_json(env: &BTreeMap<String, String>) -> String {
    #[derive(serde::Serialize)]
    struct EnvPayload<'a> {
        #[serde(rename = "Variables")]
        variables: &'a BTreeMap<String, String>,
    }
    serde_json::to_string(&EnvPayload { variables: env })
        .unwrap_or_else(|_| r#"{"Variables":{}}"#.to_string())
}

/// Parse an 8-field tab-separated `CONFIG_QUERY` row in `$var` into `{prefix}_*` shell variables.
fn parse_eight_fields(var: &str, prefix: &str) -> String {
    format!(
        "set -f\n\
         set -- ${var}\n\
         set +f\n\
         if [ \"$#\" -ne 8 ]; then\n  \
         die 'lambda-config-malformed'\n\
         fi\n\
         {prefix}_sha=\"$1\"\n\
         {prefix}_runtime=\"$2\"\n\
         {prefix}_handler=\"$3\"\n\
         {prefix}_arch=\"$4\"\n\
         {prefix}_role=\"$5\"\n\
         {prefix}_memory=\"$6\"\n\
         {prefix}_timeout=\"$7\"\n\
         {prefix}_tracing=\"$8\"\n"
    )
}

/// Compare live `Environment.Variables` (at `qualifier`, or `$LATEST` when `None`) against
/// `s.env`, setting `{flag}=1` on count mismatch or any value mismatch.
fn env_drift_snippet(s: &LambdaFunction, qualifier: Option<&str>, flag: &str) -> String {
    let fn_q = sh_squote(&s.function);
    let region_q = sh_squote(&s.region);
    let qual_arg = match qualifier {
        Some(q) => format!(" --qualifier {}", sh_squote(q)),
        None => String::new(),
    };
    let mut out = format!(
        "env_count=\"$(aws lambda get-function-configuration --function-name {fn_q}{qual_arg} \
         --region {region_q} --query 'length(Environment.Variables || `{{}}`)' --output text 2>\"$errf\")\" \
         || {{ show_err; die 'lambda-env-read-failed'; }}\n\
         if [ \"$env_count\" = None ] || [ -z \"$env_count\" ]; then\n  \
         env_count=0\n\
         fi\n\
         [ \"$env_count\" = '{count}' ] || {flag}=1\n",
        count = s.env.len(),
    );
    for (k, v) in &s.env {
        let has_q = sh_squote(&format!(
            "contains(keys(Environment.Variables || `{{}}`), '{k}')"
        ));
        let key_q = sh_squote(&format!("Environment.Variables.{k}"));
        let val_q = sh_squote(v);
        out.push_str(&format!(
            "has_env=\"$(aws lambda get-function-configuration --function-name {fn_q}{qual_arg} \
             --region {region_q} --query {has_q} --output text 2>\"$errf\")\" \
             || {{ show_err; die 'lambda-env-read-failed'; }}\n\
             [ \"$has_env\" = True ] || {flag}=1\n\
             cur_env=\"$(aws lambda get-function-configuration --function-name {fn_q}{qual_arg} \
             --region {region_q} --query {key_q} --output text 2>\"$errf\")\" \
             || {{ show_err; die 'lambda-env-read-failed'; }}\n\
             [ \"$cur_env\" = {val_q} ] || {flag}=1\n"
        ));
    }
    out
}

/// Compare the 6 configuration fields (runtime, handler, role, memory, timeout, tracing) in
/// `{prefix}_*` against `s`, setting `{cfg_flag}=1` on any mismatch, and compare code sha256 +
/// arch against `local_sha` + `s.arch`, setting `{code_flag}=1` on any mismatch.
fn field_drift_snippet(
    s: &LambdaFunction,
    prefix: &str,
    cfg_flag: &str,
    code_flag: &str,
) -> String {
    format!(
        "[ \"${prefix}_runtime\" = {rt_q} ] || {cfg_flag}=1\n\
         [ \"${prefix}_handler\" = {h_q} ] || {cfg_flag}=1\n\
         [ \"${prefix}_role\" = {role_q} ] || {cfg_flag}=1\n\
         [ \"${prefix}_memory\" = '{mem}' ] || {cfg_flag}=1\n\
         [ \"${prefix}_timeout\" = '{to}' ] || {cfg_flag}=1\n\
         [ \"${prefix}_tracing\" = {tr_q} ] || {cfg_flag}=1\n\
         [ \"${prefix}_sha\" = \"$local_sha\" ] || {code_flag}=1\n\
         [ \"${prefix}_arch\" = {arch_q} ] || {code_flag}=1\n",
        rt_q = sh_squote(RUNTIME),
        h_q = sh_squote(HANDLER),
        role_q = sh_squote(&s.role),
        mem = s.memory,
        to = s.timeout,
        tr_q = sh_squote(TRACING),
        arch_q = sh_squote(&s.arch),
    )
}

/// Verify `[Version, CodeSha256]` returned by a publish call before touching the alias.
const VERIFY_PUBLISH_SNIPPET: &str = "\
set -f
set -- $pub_out
set +f
if [ \"$#\" -ne 2 ]; then
  die 'lambda-publish-malformed'
fi
pub_ver=\"$1\"
pub_sha=\"$2\"
if [ -z \"$pub_ver\" ] || [ \"$pub_ver\" = '$LATEST' ]; then
  die 'lambda-publish-version-invalid'
fi
if [ \"$pub_sha\" != \"$local_sha\" ]; then
  die 'lambda-published-sha-mismatch'
fi
";

/// Converge `state: absent`: delete the function when present, make 0 writes on
/// `ResourceNotFoundException`, and exit 3 on any other AWS error.
fn delete_script(s: &LambdaFunction) -> String {
    format!(
        "{PRELUDE_HELPERS}\
         if aws lambda get-function-configuration --function-name {fn_q} --region {region_q} \
         --query FunctionName --output text >/dev/null 2>\"$errf\"; then\n  \
         aws lambda delete-function --function-name {fn_q} --region {region_q} >/dev/null 2>\"$errf\" \
         || {{ show_err; die 'lambda-delete-failed'; }}\n  \
         echo {deleted}\n\
         else\n  \
         if grep -q '(ResourceNotFoundException)' \"$errf\"; then\n    \
         echo {absent}\n  \
         else\n    \
         show_err\n    \
         die 'lambda-lookup-failed'\n  \
         fi\n\
         fi\n",
        fn_q = sh_squote(&s.function),
        region_q = sh_squote(&s.region),
        deleted = sh_squote(&format!("lambda-deleted:{}", s.function)),
        absent = sh_squote(&format!("lambda-absent:{}", s.function)),
    )
}

/// Create a brand-new function with `--publish`, verify `CodeSha256`, wait active, and
/// create `lambda_alias` LAST.
fn create_absent_snippet(s: &LambdaFunction) -> String {
    format!(
        "pub_out=\"$(aws lambda create-function \
         --function-name {fn_q} --region {region_q} \
         --runtime {rt_q} --handler {h_q} --architectures {arch_q} \
         --role {role_q} --memory-size '{mem}' --timeout '{to}' \
         --tracing-config {tracing_arg} --environment {env_q} \
         --zip-file \"fileb://$zip_out\" --publish \
         --query '[Version,CodeSha256]' --output text 2>\"$errf\")\" \
         || {{ show_err; die 'lambda-create-failed'; }}\n\
         {VERIFY_PUBLISH_SNIPPET}\
         aws lambda wait function-active-v2 --function-name {fn_q} --region {region_q} 2>\"$errf\" \
         || {{ show_err; die 'lambda-wait-active-failed'; }}\n\
         aws lambda create-alias --function-name {fn_q} --name {alias_q} \
         --function-version \"$pub_ver\" --region {region_q} >/dev/null 2>\"$errf\" \
         || {{ show_err; die 'lambda-create-alias-failed'; }}\n\
         printf 'lambda-created:%s:%s:%s\\n' {fn_q} {alias_q} \"$pub_ver\"\n",
        fn_q = sh_squote(&s.function),
        region_q = sh_squote(&s.region),
        rt_q = sh_squote(RUNTIME),
        h_q = sh_squote(HANDLER),
        arch_q = sh_squote(&s.arch),
        role_q = sh_squote(&s.role),
        mem = s.memory,
        to = s.timeout,
        tracing_arg = sh_squote(&format!("Mode={TRACING}")),
        env_q = sh_squote(&env_json(&s.env)),
        alias_q = sh_squote(&s.alias),
    )
}

/// Converge an existing function: exit 0 with 0 writes when `lambda_alias` already matches
/// all 8 fields + env; otherwise update config (if drifted), update code + publish (or
/// `publish-version` on config-only drift), verify published `CodeSha256 == local_sha`,
/// and move/create `lambda_alias` LAST.
fn update_present_snippet(s: &LambdaFunction) -> String {
    let fn_q = sh_squote(&s.function);
    let region_q = sh_squote(&s.region);
    let alias_q = sh_squote(&s.alias);
    let query_q = sh_squote(CONFIG_QUERY);
    let parse_alias = parse_eight_fields("alias_cfg", "alias");
    let alias_fields = field_drift_snippet(s, "alias", "alias_drift", "alias_drift");
    let alias_env = env_drift_snippet(s, Some(&s.alias), "alias_drift");
    let latest_fields = field_drift_snippet(s, "latest", "cfg_drift", "code_drift");
    let latest_env = env_drift_snippet(s, None, "cfg_drift");

    format!(
        "if alias_ver=\"$(aws lambda get-alias --function-name {fn_q} --name {alias_q} \
         --region {region_q} --query FunctionVersion --output text 2>\"$errf\")\"; then\n  \
         have_alias=yes\n\
         else\n  \
         if grep -q '(ResourceNotFoundException)' \"$errf\"; then\n    \
         have_alias=no\n    \
         alias_ver=''\n  \
         else\n    \
         show_err\n    \
         die 'lambda-alias-lookup-failed'\n  \
         fi\n\
         fi\n\
         if [ \"$have_alias\" = yes ]; then\n  \
         alias_cfg=\"$(aws lambda get-function-configuration --function-name {fn_q} \
         --qualifier {alias_q} --region {region_q} --query {query_q} --output text 2>\"$errf\")\" \
         || {{ show_err; die 'lambda-alias-config-failed'; }}\n  \
         {parse_alias}\
         alias_drift=0\n  \
         {alias_fields}\
         {alias_env}\
         if [ \"$alias_drift\" = 0 ]; then\n    \
         printf 'lambda-unchanged:%s:%s:%s\\n' {fn_q} {alias_q} \"$alias_ver\"\n    \
         exit 0\n  \
         fi\n\
         fi\n\
         cfg_drift=0\n\
         code_drift=0\n\
         {latest_fields}\
         {latest_env}\
         if [ \"$cfg_drift\" = 1 ]; then\n  \
         aws lambda update-function-configuration --function-name {fn_q} --region {region_q} \
         --runtime {rt_q} --handler {h_q} --role {role_q} --memory-size '{mem}' --timeout '{to}' \
         --tracing-config {tracing_arg} --environment {env_q} >/dev/null 2>\"$errf\" \
         || {{ show_err; die 'lambda-update-config-failed'; }}\n  \
         aws lambda wait function-updated-v2 --function-name {fn_q} --region {region_q} 2>\"$errf\" \
         || {{ show_err; die 'lambda-wait-updated-failed'; }}\n\
         fi\n\
         if [ \"$code_drift\" = 1 ]; then\n  \
         pub_out=\"$(aws lambda update-function-code --function-name {fn_q} --region {region_q} \
         --zip-file \"fileb://$zip_out\" --architectures {arch_q} --publish \
         --query '[Version,CodeSha256]' --output text 2>\"$errf\")\" \
         || {{ show_err; die 'lambda-update-code-failed'; }}\n  \
         aws lambda wait function-updated-v2 --function-name {fn_q} --region {region_q} 2>\"$errf\" \
         || {{ show_err; die 'lambda-wait-updated-failed'; }}\n\
         else\n  \
         pub_out=\"$(aws lambda publish-version --function-name {fn_q} --region {region_q} \
         --code-sha256 \"$local_sha\" --query '[Version,CodeSha256]' --output text 2>\"$errf\")\" \
         || {{ show_err; die 'lambda-publish-failed'; }}\n\
         fi\n\
         {VERIFY_PUBLISH_SNIPPET}\
         if [ \"$have_alias\" = yes ]; then\n  \
         aws lambda update-alias --function-name {fn_q} --name {alias_q} \
         --function-version \"$pub_ver\" --region {region_q} >/dev/null 2>\"$errf\" \
         || {{ show_err; die 'lambda-update-alias-failed'; }}\n\
         else\n  \
         aws lambda create-alias --function-name {fn_q} --name {alias_q} \
         --function-version \"$pub_ver\" --region {region_q} >/dev/null 2>\"$errf\" \
         || {{ show_err; die 'lambda-create-alias-failed'; }}\n\
         fi\n\
         printf 'lambda-updated:%s:%s:%s\\n' {fn_q} {alias_q} \"$pub_ver\"\n",
        rt_q = sh_squote(RUNTIME),
        h_q = sh_squote(HANDLER),
        arch_q = sh_squote(&s.arch),
        role_q = sh_squote(&s.role),
        mem = s.memory,
        to = s.timeout,
        tracing_arg = sh_squote(&format!("Mode={TRACING}")),
        env_q = sh_squote(&env_json(&s.env)),
    )
}

/// Generate the `lambda_function` apply script (W08c #1660).
pub fn apply_script(resource: &Resource) -> String {
    let s = match spec_of(resource) {
        Ok(s) => s,
        Err(e) => return reject(&e.to_string()),
    };
    if s.absent {
        return delete_script(&s);
    }
    let fn_q = sh_squote(&s.function);
    let region_q = sh_squote(&s.region);
    let query_q = sh_squote(CONFIG_QUERY);
    let parse_latest = parse_eight_fields("latest_cfg", "latest");
    format!(
        "{PRELUDE_HELPERS}{build}\
         if latest_cfg=\"$(aws lambda get-function-configuration --function-name {fn_q} \
         --region {region_q} --query {query_q} --output text 2>\"$errf\")\"; then\n  \
         {parse_latest}\
         have_fn=yes\n\
         else\n  \
         if grep -q '(ResourceNotFoundException)' \"$errf\"; then\n    \
         have_fn=no\n  \
         else\n    \
         show_err\n    \
         die 'lambda-lookup-failed'\n  \
         fi\n\
         fi\n\
         if [ \"$have_fn\" = no ]; then\n\
         {create}\
         else\n\
         {update}\
         fi\n",
        build = build_and_package_snippet(&s),
        create = create_absent_snippet(&s),
        update = update_present_snippet(&s),
    )
}
