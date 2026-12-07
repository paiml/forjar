//! Script generators for `sqs_queue`. Check, state query, and apply (create, or write
//! changed attributes) are wired; delete is the next slice of #1639.

use super::spec_of;
use crate::core::shell_escape::sh_squote;
use crate::core::types::Resource;

/// A refused declaration is a failure, not drift: exit 2, never 1 (which means absent).
fn reject(msg: &str) -> String {
    format!("echo {} >&2; exit 2", sh_squote(&format!("REFUSED: {msg}")))
}

/// Read-only probe of one queue. Found: exit 0. `NonExistentQueue`: drift, exit 1.
/// Any other failure (expired credentials, throttling, a missing `aws`) is exit 2 and
/// is never read as "absent", or apply would try to create a queue it cannot own.
pub fn check_script(resource: &Resource) -> String {
    let s = match spec_of(resource) {
        Ok(s) => s,
        Err(e) => return reject(&e),
    };
    format!(
        "LC_ALL=C; export LC_ALL\n\
         if err=\"$(aws sqs get-queue-url --queue-name {q} --region {r} 2>&1)\"; then\n  \
         echo {found}\n\
         else\n  \
         case \"$err\" in\n    \
         *'(AWS.SimpleQueueService.NonExistentQueue)'*) echo {missing}; exit 1;;\n    \
         *) echo 'queue-lookup-failed' >&2; echo \"$err\" >&2; exit 2;;\n  \
         esac\n\
         fi\n",
        q = sh_squote(&s.queue),
        r = sh_squote(&s.region),
        found = sh_squote(&format!("queue={} present=yes", s.queue)),
        missing = sh_squote(&format!("queue={} present=no", s.queue)),
    )
}

/// The state-query reads for what apply converges beyond the three numeric attributes: one
/// line per declared tag, and the redrive policy when a DLQ is declared. Each is appended to
/// `$extra`; a failed read exits 2. Empty when the declaration has neither, so that queue's
/// output (and its state hash) stays as it was. Undeclared tags and policies are not read:
/// apply never removes them.
fn state_extras(s: &super::SqsQueue) -> String {
    let r = sh_squote(&s.region);
    let read = |call: &str, query: &str, label: &str, failed: &str| {
        format!(
            r#"cur="$(aws sqs {call} --queue-url "$url" --region {r} {query} --output text)" || {{ echo '{failed}' >&2; exit 2; }}
extra="$extra"{label}"$cur"'
'
"#,
            label = sh_squote(label),
        )
    };
    let mut out: String = s
        .tags
        .keys()
        .map(|k| {
            let query = format!("--query {}", sh_squote(&format!("Tags.\"{k}\"")));
            let label = format!("tag:{k}=");
            read("list-queue-tags", &query, &label, "tags-read-failed")
        })
        .collect();
    if s.dlq.is_some() {
        out.push_str(&read(
            "get-queue-attributes",
            "--attribute-names RedrivePolicy --query Attributes.RedrivePolicy",
            "redrive=",
            "redrive-read-failed",
        ));
    }
    out
}

/// Read-only state of one queue: `present=no` when it is absent (state, not an error),
/// else the three numeric attributes, then the declared tags and redrive policy as they
/// are live. A lookup or read that is refused exits 2 and never reports `present=no`.
pub fn state_query_script(resource: &Resource) -> String {
    let s = match spec_of(resource) {
        Ok(s) => s,
        Err(e) => return reject(&e),
    };
    let extras = state_extras(&s);
    let (reads, report) = if extras.is_empty() {
        (String::new(), "")
    } else {
        (format!("extra=''\n{extras}"), "printf '%s' \"$extra\"\n")
    };
    format!(
        "LC_ALL=C; export LC_ALL\n\
         errf=\"$(mktemp)\"\n\
         if url=\"$(aws sqs get-queue-url --queue-name {q} --region {r} --query QueueUrl --output text 2>\"$errf\")\"; then\n  \
         if attrs=\"$(aws sqs get-queue-attributes --queue-url \"$url\" --region {r} \
         --attribute-names VisibilityTimeout MessageRetentionPeriod ReceiveMessageWaitTimeSeconds \
         --query 'Attributes.[VisibilityTimeout,MessageRetentionPeriod,ReceiveMessageWaitTimeSeconds]' \
         --output text 2>\"$errf\")\"; then\n    \
         set -- $attrs\n    \
         if [ \"$#\" -ne 3 ]; then\n      \
         rm -f \"$errf\"; echo 'queue-attributes-malformed' >&2; exit 2\n    \
         fi\n    \
         rm -f \"$errf\"\n    \
         {reads}\
         echo {prefix}\" present=yes visibility_timeout_s=$1 retention_s=$2 receive_wait_s=$3\"\n  \
         {report}\
         else\n    \
         cat \"$errf\" >&2; rm -f \"$errf\"; echo 'queue-attributes-failed' >&2; exit 2\n  \
         fi\n\
         else\n  \
         if grep -q 'AWS.SimpleQueueService.NonExistentQueue' \"$errf\"; then\n    \
         rm -f \"$errf\"; echo {prefix}' present=no'\n  \
         else\n    \
         cat \"$errf\" >&2; rm -f \"$errf\"; echo 'queue-lookup-failed' >&2; exit 2\n  \
         fi\n\
         fi\n",
        q = sh_squote(&s.queue),
        r = sh_squote(&s.region),
        prefix = sh_squote(&format!("queue={}", s.queue)),
    )
}

/// The attributes this slice converges, as `Name=value` pairs. Numbers only: nothing to quote.
fn attr_pairs(s: &super::SqsQueue) -> String {
    format!(
        "VisibilityTimeout={},MessageRetentionPeriod={},ReceiveMessageWaitTimeSeconds={}",
        s.visibility_timeout_s, s.retention_s, s.receive_wait_s
    )
}

/// Converge an absent queue: delete it when present; a `NonExistentQueue` lookup is
/// already converged and makes no write. Any other lookup failure exits 2.
fn delete_script(s: &super::SqsQueue) -> String {
    format!(
        "LC_ALL=C; export LC_ALL\n\
         errf=\"$(mktemp)\"\n\
         if url=\"$(aws sqs get-queue-url --queue-name {q} --region {r} --query QueueUrl --output text 2>\"$errf\")\"; then\n  \
         rm -f \"$errf\"\n  \
         aws sqs delete-queue --queue-url \"$url\" --region {r} >/dev/null \
         || {{ echo 'delete-queue-failed' >&2; exit 2; }}\n  \
         echo {deleted}\n\
         else\n  \
         if grep -q 'AWS.SimpleQueueService.NonExistentQueue' \"$errf\"; then\n    \
         rm -f \"$errf\"\n    \
         echo {absent}\n  \
         else\n    \
         cat \"$errf\" >&2; rm -f \"$errf\"; echo 'queue-lookup-failed' >&2; exit 2\n  \
         fi\n\
         fi\n",
        q = sh_squote(&s.queue),
        r = sh_squote(&s.region),
        deleted = sh_squote(&format!("queue={} deleted", s.queue)),
        absent = sh_squote(&format!("queue={} absent", s.queue)),
    )
}

/// The declared tags as a JSON object, the form `--tags` takes. serde escapes quotes and
/// backslashes, so a hostile value reaches the aws CLI as one literal argument.
fn tags_json(s: &super::SqsQueue) -> String {
    serde_json::to_string(&s.tags).unwrap_or_else(|_| "{}".into())
}

/// One read-back check per declared tag. A value that differs, or a tag that is missing
/// (`text` prints `None`, which `spec_of` refuses as a declared value), sets `tags_drift`.
/// A failed read exits 2 and never reaches a write.
fn tag_checks(s: &super::SqsQueue) -> String {
    s.tags
        .iter()
        .map(|(k, v)| {
            format!(
                "cur=\"$(aws sqs list-queue-tags --queue-url \"$url\" --region {r} --query {query} --output text 2>\"$errt\")\" \
                 || {{ show_err; die 'tags-read-failed'; }}\n         \
                 [ \"$cur\" = {val} ] || tags_drift=1\n         ",
                r = sh_squote(&s.region),
                query = sh_squote(&format!("Tags.\"{k}\"")),
                val = sh_squote(v),
            )
        })
        .collect()
}

/// Failure exits of the apply script. The I8 lint judges one line at a time, and reads
/// words such as `name` or `dir` in the AWS arguments or a declared tag as a sign that a
/// file command on the same line takes outside input. So no `cat` or `rm` is written on
/// a command's line: these functions run them on the script's own `mktemp` files.
const FAILURE_HELPERS: &str = r#"show_err() {
  cat "$errt" >&2
}
die() {
  rm -f "$errf" "$errt"
  echo "$1" >&2
  exit 2
}
"#;

/// Resolve the dead-letter queue's ARN and the canonical redrive policy. A DLQ that does not
/// exist exits 2: the policy cannot name it. Empty when the declaration has no DLQ.
fn dlq_prelude(s: &super::SqsQueue) -> String {
    let Some((dq, n)) = &s.dlq else {
        return String::new();
    };
    format!(
        r#"dlqurl="$(aws sqs get-queue-url --queue-name {dq} --region {r} --query QueueUrl --output text 2>"$errt")" || {{ show_err; die 'dlq-lookup-failed'; }}
dlqarn="$(aws sqs get-queue-attributes --queue-url "$dlqurl" --region {r} --attribute-names QueueArn --query Attributes.QueueArn --output text 2>"$errt")" || {{ show_err; die 'dlq-lookup-failed'; }}
rp_json='{{"deadLetterTargetArn":"'"$dlqarn"'","maxReceiveCount":{n}}}'
rp_attr='{{"RedrivePolicy":"{{\"deadLetterTargetArn\":\"'"$dlqarn"'\",\"maxReceiveCount\":{n}}}"}}'
"#,
        dq = sh_squote(dq),
        r = sh_squote(&s.region),
        n = n,
    )
}

/// Read back the redrive policy of a present queue and set `redrive_drift` when it differs.
/// A failed read exits 2 and no write has run yet. Empty when the declaration has no DLQ.
fn redrive_read(s: &super::SqsQueue) -> String {
    if s.dlq.is_none() {
        return String::new();
    }
    format!(
        r#"redrive_drift=0
    cur="$(aws sqs get-queue-attributes --queue-url "$url" --region {r} --attribute-names RedrivePolicy --query Attributes.RedrivePolicy --output text 2>"$errt")" || {{ show_err; die 'redrive-read-failed'; }}
    [ "$cur" = "$rp_json" ] || redrive_drift=1
    "#,
        r = sh_squote(&s.region),
    )
}

/// Write the redrive policy of a present queue when `redrive_read` found it differs. Runs
/// after every read. Empty when the declaration has no DLQ.
fn redrive_write(s: &super::SqsQueue) -> String {
    if s.dlq.is_none() {
        return String::new();
    }
    format!(
        r#"if [ "$redrive_drift" = 1 ]; then aws sqs set-queue-attributes --queue-url "$url" --region {r} --attributes "$rp_attr" >/dev/null || die 'set-redrive-failed'; if [ "$changed" = none ]; then changed=redrive; fi; fi
    "#,
        r = sh_squote(&s.region),
    )
}

/// Attach the redrive policy to a queue just created. Empty when the declaration has no DLQ.
fn redrive_create(s: &super::SqsQueue) -> String {
    if s.dlq.is_none() {
        return String::new();
    }
    format!(
        r#"aws sqs set-queue-attributes --queue-url "$newurl" --region {r} --attributes "$rp_attr" >/dev/null || {{ echo 'set-redrive-failed' >&2; exit 2; }}
    "#,
        r = sh_squote(&s.region),
    )
}

/// Converge one queue to its declaration. A queue that is absent is created with its
/// attributes and tags; a present queue is written only when an attribute or a declared
/// tag differs, so a second apply makes zero writes. A present queue reads every attribute,
/// tag and redrive policy first and computes drift flags; all writes run after the last
/// read. A lookup or read that fails for any other reason exits 2 and never creates or writes.
pub fn apply_script(resource: &Resource) -> String {
    let s = match spec_of(resource) {
        Ok(s) => s,
        Err(e) => return reject(&e),
    };
    if s.absent {
        return delete_script(&s);
    }
    let fifo_attr = if s.fifo { ",FifoQueue=true" } else { "" };
    let create_tags = if s.tags.is_empty() {
        String::new()
    } else {
        format!(" --tags {}", sh_squote(&tags_json(&s)))
    };
    format!(
        "LC_ALL=C; export LC_ALL\n\
         errf=\"$(mktemp)\"\n\
         errt=\"$(mktemp)\"\n\
         {FAILURE_HELPERS}\
         {dlq_prelude}\
         if url=\"$(aws sqs get-queue-url --queue-name {q} --region {r} --query QueueUrl --output text 2>\"$errf\")\"; then\n  \
         if attrs=\"$(aws sqs get-queue-attributes --queue-url \"$url\" --region {r} \
         --attribute-names VisibilityTimeout MessageRetentionPeriod ReceiveMessageWaitTimeSeconds \
         --query 'Attributes.[VisibilityTimeout,MessageRetentionPeriod,ReceiveMessageWaitTimeSeconds]' \
         --output text 2>\"$errf\")\"; then\n    \
         set -- $attrs\n    \
         if [ \"$#\" -ne 3 ]; then\n      \
         rm -f \"$errf\" \"$errt\"; echo 'queue-attributes-malformed' >&2; exit 2\n    \
         fi\n    \
         rm -f \"$errf\"\n    \
         changed=none\n    \
         attr_drift=0\n    \
         if [ \"$1\" != {vt} ] || [ \"$2\" != {ret} ] || [ \"$3\" != {rw} ]; then attr_drift=1; fi\n    \
         tags_drift=0\n    \
         {tag_checks}\
         {redrive_read}\
         if [ \"$attr_drift\" = 1 ]; then\n      \
         aws sqs set-queue-attributes --queue-url \"$url\" --region {r} --attributes {attrs_decl} \
         >/dev/null || die 'set-queue-attributes-failed'\n      \
         changed=attributes\n    \
         fi\n    \
         if [ \"$tags_drift\" = 1 ]; then\n      \
         aws sqs tag-queue --queue-url \"$url\" --region {r} --tags {tags_decl} >/dev/null \
         || die 'tag-queue-failed'\n      \
         if [ \"$changed\" = none ]; then changed=tags; fi\n    \
         fi\n    \
         {redrive_write}rm -f \"$errt\"\n    \
         if [ \"$changed\" = none ]; then\n      \
         echo {unchanged}\n    \
         else\n      \
         echo {queue_prefix}\" changed=$changed\"\n    \
         fi\n  \
         else\n    \
         cat \"$errf\" >&2; rm -f \"$errf\" \"$errt\"; echo 'queue-attributes-failed' >&2; exit 2\n  \
         fi\n\
         else\n  \
         if grep -q 'AWS.SimpleQueueService.NonExistentQueue' \"$errf\"; then\n    \
         rm -f \"$errf\" \"$errt\"\n    \
         newurl=\"$(aws sqs create-queue --queue-name {q} --region {r} --attributes {attrs_decl}{fifo}{create_tags} --query QueueUrl --output text)\" \
         || {{ echo 'create-queue-failed' >&2; exit 2; }}\n    \
         {redrive_create}echo {created}\n  \
         else\n    \
         cat \"$errf\" >&2; rm -f \"$errf\" \"$errt\"; echo 'queue-lookup-failed' >&2; exit 2\n  \
         fi\n\
         fi\n",
        q = sh_squote(&s.queue),
        r = sh_squote(&s.region),
        vt = s.visibility_timeout_s,
        ret = s.retention_s,
        rw = s.receive_wait_s,
        attrs_decl = sh_squote(&attr_pairs(&s)),
        tags_decl = sh_squote(&tags_json(&s)),
        tag_checks = tag_checks(&s),
        dlq_prelude = dlq_prelude(&s),
        redrive_read = redrive_read(&s),
        redrive_write = redrive_write(&s),
        redrive_create = redrive_create(&s),
        fifo = fifo_attr,
        create_tags = create_tags,
        unchanged = sh_squote(&format!("queue={} unchanged", s.queue)),
        queue_prefix = sh_squote(&format!("queue={}", s.queue)),
        created = sh_squote(&format!("queue={} created", s.queue)),
    )
}
