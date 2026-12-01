//! FJ-033: Cron resource handler.
//!
//! Manages scheduled tasks via crontab entries.

use crate::core::shell_escape::sh_squote;
use crate::core::types::Resource;
use crate::resources::verdict;

/// The two lines that decide whether this script needs `sudo`.
///
/// forjar#348: only `apply_script` carried them. The apply wrote into root's
/// crontab under sudo while `check_script` read the invoking SSH user's and
/// reported the job missing forever — a resource that was correctly installed
/// and permanently unconvergeable, blocking every dependent.
///
/// `crontab -u <user>` refuses EVERY non-root caller — cronie exits with
/// "must be privileged to use -u" even for the caller's own username — so
/// READING another user's crontab is exactly as privileged as writing it.
/// One copy, three call sites.
const SUDO_PREAMBLE: &str = "SUDO=\"\"\n[ \"$(id -u)\" -ne 0 ] && SUDO=\"sudo\"";

/// Refuse to answer when the crontab cannot be read at all.
///
/// Modelled on `service::SYSTEMD_CHECK_GUARD`. `crontab -l` exits 1 for BOTH
/// "no crontab for user" and EPERM, so the honest signal has to be taken
/// BEFORE the read; without it a host with no passwordless sudo just moves the
/// false `missing:` one step later. `cli::check` maps exit 2 to SKIP —
/// forjar cannot observe another user's crontab without privilege, and that is
/// neither a pass nor a failure.
///
/// forjar#848: the probe is the READ itself (`sudo -n crontab -u U -l`), not
/// `sudo -n true`. A least-privilege sudoers rule that grants only
/// `/usr/bin/crontab` refuses `true`, so the old probe SKIPped a host whose
/// crontab was perfectly observable. Only a refusal printed by sudo itself
/// (`sudo: ...`, `Sorry, user ...`) or a missing sudo (`sh: sudo: not found`, `bash: line N: sudo: command not found`) skips; `no crontab for <user>` and every other crontab error
/// fall through to the fail-closed read.
fn crontab_check_guard(u: &str) -> String {
    format!(
        "if [ \"$(id -u)\" -ne 0 ] && LC_ALL=C sudo -n crontab -u {u} -l 2>&1 >/dev/null | grep -Eq '^(sudo:|Sorry, user|[^ :]*sh: (line [0-9]+: |[0-9]+: )?sudo: (command )?not found)'; then\n  \
           echo 'FORJAR_SKIP: sudo unavailable - crontab state is not observable here'\n  \
           exit 2\n\
         fi"
    )
}

/// Refuse by name when a forjar marker is present without its intact block.
///
/// forjar#445: a human edit that leaves `# forjar:<name>` but changes the
/// `# forjar-cmd:<name>` line (or drops it) makes the block non-intact, so
/// `delete_block` stops at the marker, the edited line stays, and a fresh
/// block is appended: two jobs scheduled, one not forjar's. forjar deletes
/// nothing it did not write, so the honest answer is to refuse and leave the
/// crontab unchanged. Intact means: marker, then exactly the cmd marker, then
/// one entry line. The entry line's CONTENT is not compared: an edited entry
/// under intact markers is a block forjar wrote, and it is replaced, not
/// refused. Its SHAPE is checked: a blank or `#` line is not an entry, it is
/// what remains when the entry was deleted or commented out, and `delete_block`
/// would otherwise drop it as if it were forjar's (a sibling's marker, a human
/// note).
fn intact_block_guard(name: &str, marker: &str, cmd_marker: &str) -> String {
    let msg = sh_squote(&format!(
        "forjar: cron '{name}': the block under '# forjar:{name}' has been edited by hand; remove it or restore it before forjar manages this job"
    ));
    format!(
        "if ! printf '%s\\n' \"$EXISTING\" | FJ_M={marker} FJ_C={cmd_marker} awk \
         'd==1{{if($0!=ENVIRON[\"FJ_C\"])bad=1;d=2;next}} d==2{{if($0~/^[ \\t]*(#|$)/)bad=1;d=0;next}} \
         $0==ENVIRON[\"FJ_M\"]{{d=1;next}} END{{if(d)bad=1;exit bad?3:0}}'; then\n  \
           printf '%s\\n' {msg} >&2\n  \
           exit 1\n\
         fi"
    )
}

/// Delete this resource's whole block — marker, cmd_marker, entry — from stdin.
///
/// forjar#362: the two `grep -v`s this replaces dropped only the two COMMENT
/// lines, so the job itself survived every re-apply and a fresh copy was
/// appended below it. Editing `schedule:` in the config left the OLD job
/// scheduled forever, outside any marker block, while drift, check and plan all
/// reported converged.
///
/// Two properties the `grep -v`s did not have:
///
/// - EXACT-LINE. `grep -v '# forjar:backup'` is a substring match, so applying
///   `backup` deleted a sibling `backup-db`'s markers too, orphaning its still
///   scheduled job and flipping its own check to `missing:`.
/// - BLOCK-SHAPED, and only when the block is intact. The entry line is dropped
///   only when it follows the marker AND the cmd_marker in order, so a crontab
///   a human has already edited by hand loses its markers and nothing else.
///
/// The markers travel in the environment rather than through `awk -v`, which
/// applies backslash-escape processing to its value and would silently fail to
/// match a name containing one.
fn delete_block(marker: &str, cmd_marker: &str) -> String {
    format!(
        "FJ_M={marker} FJ_C={cmd_marker} awk \
         '$0==ENVIRON[\"FJ_M\"]{{d=1;next}} \
         d==1&&$0==ENVIRON[\"FJ_C\"]{{d=2;next}} \
         d==2{{d=0;next}} {{d=0}} 1'"
    )
}

/// The crontab this resource owns, escaped for the shell.
///
/// apply, check and state_query each defaulted to `root` independently, which
/// is how they were able to disagree. They delegate here instead.
fn crontab_user(resource: &Resource) -> String {
    sh_squote(resource.owner.as_deref().unwrap_or("root"))
}

/// Read the user's crontab into `$EXISTING`, failing CLOSED.
///
/// `crontab -l` exits 1 for both "no crontab for <user>" and every real error,
/// so the message decides, and the read sets `LC_ALL=C` (as a prefix assignment,
/// never `sudo env`, so a crontab-only sudoers rule still matches; sudo passes it
/// when `env_keep` holds `LC_*`, else a localized message fails closed) so that message is
/// not English-by-accident. `on_none` runs for the benign case (nothing
/// installed); anything else prints the error and exits 1 with nothing
/// written. apply (present and absent) and check all read through this, so
/// they cannot disagree about an unreadable crontab.
fn read_existing(u: &str, on_none: &str) -> String {
    format!(
        "ERR=$(mktemp)\n\
         trap 'rm -f \"$ERR\"' EXIT\n\
         RC=0\n\
         EXISTING=$(LC_ALL=C $SUDO crontab -u {u} -l 2>\"$ERR\") || RC=$?\n\
         if [ \"$RC\" -ne 0 ]; then\n  \
           if [ \"$(grep -c '^no crontab' \"$ERR\")\" -ge 1 ]; then\n    \
             {on_none}\n  \
           else\n    \
             cat \"$ERR\" >&2\n    \
             printf '%s\\n' \"forjar: cannot read the crontab; refusing to rewrite it\" >&2\n    \
             exit 1\n  \
           fi\n\
         fi"
    )
}

/// Generate shell script to check if a cron job exists.
pub fn check_script(resource: &Resource) -> String {
    let name = resource.name.as_deref().unwrap_or("unknown");
    let u = crontab_user(resource);
    let marker = sh_squote(&format!("# forjar:{name}"));
    // forjar#362: -x, not a bare -F. A substring match reported `exists:backup`
    // for a crontab holding only `# forjar:backup-db`.
    // #1427: `state: absent` converges when the marker is GONE. The check used
    // to ignore `state` and always demand the marker, so a removed job could
    // never pass `forjar check`.
    let verdict = if resource.state.as_deref() == Some("absent") {
        verdict::single(
            &format!("! printf '%s\\n' \"$EXISTING\" | grep -qFx {marker}"),
            &format!("missing:{name}"),
            &format!("exists:{name}"),
        )
    } else {
        verdict::single(
            &format!("printf '%s\\n' \"$EXISTING\" | grep -qFx {marker}"),
            &format!("exists:{name}"),
            &format!("missing:{name}"),
        )
    };
    let read = read_existing(&u, "EXISTING=''");
    let guard = crontab_check_guard(&u);
    format!("{guard}\n{SUDO_PREAMBLE}\n{read}\n{verdict}")
}

/// The `state: absent` script. It fails CLOSED.
///
/// The read used to be `crontab -l 2>/dev/null || true`, so any failed read
/// (EPERM, a broken sudo, a missing binary) became an empty string, the block
/// filter turned it into an empty crontab, and `crontab -` installed it over
/// the user's real one (found by the infra#2441 review).
///
/// `crontab -l` exits 1 for both "no crontab for <user>" and every real error,
/// so the exit code alone cannot tell them apart: the message decides. Only
/// `no crontab for` means there is nothing to remove. Anything else exits 1
/// with the read error on stderr and installs nothing. The install happens
/// only when the filter actually removed lines; a crontab without this
/// resource's block is converged and is never rewritten.
fn absent_script(u: &str, strip: &str, intact: &str) -> String {
    let read = read_existing(u, "exit 0");
    format!(
        "set -euo pipefail\n\
         {SUDO_PREAMBLE}\n\
         {read}\n\
         {intact}\n\
         KEPT=$(printf '%s\\n' \"$EXISTING\" | {strip})\n\
         [ \"$KEPT\" = \"$EXISTING\" ] && exit 0\n\
         printf '%s\\n' \"$KEPT\" | $SUDO crontab -u {u} -"
    )
}

/// Generate shell script to add/remove a cron entry.
pub fn apply_script(resource: &Resource) -> String {
    let name = resource.name.as_deref().unwrap_or("unknown");
    let state = resource.state.as_deref().unwrap_or("present");

    let u = crontab_user(resource);
    let marker = sh_squote(&format!("# forjar:{name}"));
    let cmd_marker = sh_squote(&format!("# forjar-cmd:{name}"));
    let strip = delete_block(&marker, &cmd_marker);
    let intact = intact_block_guard(name, &marker, &cmd_marker);

    match state {
        "absent" => absent_script(&u, &strip, &intact),
        _ => {
            let schedule = resource.schedule.as_deref().unwrap_or("* * * * *");
            let command = resource.command.as_deref().unwrap_or("true");
            // The crontab content line must stay literal in the user's
            // crontab; escape the whole `schedule command` string as one word.
            let entry = sh_squote(&format!("{schedule} {command}"));

            let read = read_existing(&u, "EXISTING=''");
            format!(
                "set -euo pipefail\n\
                 {SUDO_PREAMBLE}\n\
                 {read}\n\
                 {intact}\n\
                 EXISTING=$(printf '%s\\n' \"$EXISTING\" | {strip})\n\
                 {{\n\
                   echo \"$EXISTING\"\n\
                   echo {marker}\n\
                   echo {cmd_marker}  \n\
                   echo {entry}\n\
                 }} | $SUDO crontab -u {u} -"
            )
        }
    }
}

/// Generate shell to query cron state (for BLAKE3 hashing).
///
/// forjar#348 applies here too, and this half is the more expensive one: an
/// unprivileged read made the observable `cron=MISSING:<name>` for a job that
/// exists, so the lock recorded "absent" as the observed state and drift
/// detection was wrong in the same direction as the check.
///
/// forjar#362: `grep -A1` captured the marker and the cmd_marker and stopped
/// one line short of the job. Both captured lines are pure functions of
/// `resource.name`, so the digest was the SAME for every schedule and every
/// command — forjar detected only whether its own marker was still there.
/// `-A2` reaches the entry line; `-Fx` stops a prefix-sibling's block from
/// widening the window (which is what made a naive re-test of #362 come back
/// green).
///
/// Widening the observable moves the recorded digest for every cron resource,
/// so each one reports drift once after upgrade and then settles.
pub fn state_query_script(resource: &Resource) -> String {
    let name = resource.name.as_deref().unwrap_or("unknown");
    let u = crontab_user(resource);
    let marker = sh_squote(&format!("# forjar:{name}"));
    // An unreadable crontab is an error, not `cron=MISSING`: the lock would
    // otherwise record "absent" for a job that may well exist.
    let read = read_existing(&u, "EXISTING=''");
    format!(
        "{SUDO_PREAMBLE}\n\
         {read}\n\
         printf '%s\\n' \"$EXISTING\" | grep -A2 -Fx {marker} || echo {}",
        sh_squote(&format!("cron=MISSING:{name}"))
    )
}
