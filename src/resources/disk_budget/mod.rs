//! FJ-036: `disk_budget` resource handler — free space as declared state.
//!
//! # Problem
//!
//! Disk exhaustion on a build machine is not an incident that announces itself.
//! On lambda-labs (2026-08-15) `/` reached 100% with 1.2G free while a reaper
//! ran on schedule every night, exited 0 every night, and reclaimed 1.6G in a
//! month. It was deployed. It was enabled. `systemctl` said active. It had a
//! fixed 7-day idle TTL, so on a box whose build trees turn over in two days
//! every candidate it examined was legitimately "recent" and it correctly
//! declined to delete anything, all the way to 100%. It also matched build
//! directories by name (`target`, `target-local`, `target-private`) and so
//! never saw the `.target` dirs holding 189G.
//!
//! Nothing in that system was in a position to notice. The reaper did not read
//! `df`; the machine had no declared budget to be measured against; a
//! successful-but-useless run was indistinguishable from a healthy one.
//!
//! # Model
//!
//! `disk_budget` makes free space a first-class declared property of a machine,
//! the way a package version or a mount point already is:
//!
//! ```yaml
//! root-budget:
//!   type: disk_budget
//!   machine: lambda-labs
//!   path: /
//!   sudo: true
//!   budget_high_watermark_pct: 85    # reclaim triggers here
//!   budget_target_free_pct: 20       # ...and runs until this much is free
//!   budget_critical_free_gb: 50      # below this, drift fails hard
//!   budget_reclaim:
//!     - name: dead-agent-scratchpads
//!       kind: claude_scratchpad
//!       roots: ["/tmp/claude-1000"]
//!     - name: abandoned-agent-worktrees
//!       kind: abandoned_worktree
//!       roots: ["/home/noah/src/aprender/.claude/worktrees"]
//!     - name: idle-build-dirs
//!       kind: cargo_target
//!       roots: ["/home/noah/src"]
//! ```
//!
//! `apply` installs a generated reaper plus its timer and runs one pass.
//! `state_query` publishes the health CLASS — not the raw byte counts, which
//! change every second and would make every machine permanently drifted — so
//! `forjar drift` fails when a machine is over budget, when its reaper has gone
//! stale, or when a triggered pass reclaimed nothing.
//!
//! Inodes: `budget_inode_high_watermark_pct` is the used share at which the tier is `pressure`.
//! With `budget_inode_target_used_pct` the pass also frees inodes down to that share. It deletes
//! nothing for inodes unless the eligible candidates are measured to hold enough of them.
//!
//! Named directories: `budget_remove_dirs` lists git clones that `apply` removes, whatever the
//! watermark, and again if one comes back (not with `policy.tripwire: false`). The timer, `drift
//! --auto-remediate`, `agent --auto-apply` and `watch --apply` never do; `apply` from cron or a
//! unit, and `trigger`, count as started by hand. Each must be clean, without a stash, an
//! unfinished git operation or a submodule, with every commit of its refs and its reflog on a
//! remote branch. No process may use it, and no mount may be on it, in it or of it. Otherwise, or
//! when one of these cannot be checked, it is kept and `apply` fails. Files that git ignores,
//! tags, branch names, hooks and the git config go with it. "Pushed" means what the clone last
//! saw of its remote. Not seen: a clone that is a layer of an overlay mount, a clone made from
//! this one with `--shared` or `--reference` (it breaks), an old graft file, git-lfs or git-annex
//! content that was never uploaded, a process in a PID namespace that is not visible, a write
//! after the git checks, and a mount or process that starts after the last look.
//! Take the entry out of the config when it is done.

use crate::core::shell_escape::sh_squote;
use crate::core::types::{validate_pct, DiskBudget, Resource};
use crate::core::types::{
    DEFAULT_CRITICAL_FREE_GB, DEFAULT_HIGH_WATERMARK_PCT, DEFAULT_SCHEDULE, DEFAULT_TARGET_FREE_PCT,
};

mod detect;
mod inodes;
mod named;
mod reaper;
mod ttl;
mod units;

#[cfg(test)]
mod tests;

/// Heartbeat freshness window, as a multiple of the timer period. A reaper that
/// has not written status in this long is `stale` — the silent-desync detector.
const STALE_AFTER_MISSED_RUNS: u64 = 3;

/// Resolve a validated [`DiskBudget`] from a resource's declared fields.
///
/// # Errors
///
/// Returns `Err` when `path` is absent or the watermark pair lacks hysteresis.
pub fn budget_of(resource: &Resource) -> Result<DiskBudget, String> {
    let path = resource
        .path
        .as_deref()
        .ok_or_else(|| "disk_budget requires `path` (the filesystem to budget)".to_string())?;
    let mut budget = DiskBudget::new(
        path,
        resource
            .budget
            .high_watermark_pct
            .unwrap_or(DEFAULT_HIGH_WATERMARK_PCT),
        resource
            .budget
            .target_free_pct
            .unwrap_or(DEFAULT_TARGET_FREE_PCT),
        resource
            .budget
            .critical_free_gb
            .unwrap_or(DEFAULT_CRITICAL_FREE_GB),
        resource
            .budget
            .schedule
            .as_deref()
            .unwrap_or(DEFAULT_SCHEDULE),
        resource.budget.reclaim.clone(),
    )?;
    if let Some(pct) = resource.budget.inode_high_watermark_pct {
        validate_pct("inode_high_watermark_pct", pct)?;
        budget.inode_high_watermark_pct = Some(pct);
    }
    budget.inode_target_used_pct =
        inodes::target_of(&resource.budget).map_err(|e| e.to_string())?;
    for rule in &budget.reclaim {
        ttl::validate_rule(rule).map_err(|e| e.to_string())?;
    }
    named::validate(&resource.budget, &budget.path).map_err(|e| e.to_string())?;
    Ok(budget)
}

/// Filesystem-safe slug for a mount path (`/` -> `root`, `/mnt/x` -> `mnt-x`).
fn slug(path: &str) -> String {
    let s: String = path
        .trim_matches('/')
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    if s.is_empty() {
        "root".to_string()
    } else {
        s
    }
}

fn script_path(path: &str) -> String {
    format!("/usr/local/sbin/forjar-disk-budget-{}.sh", slug(path))
}
fn service_name(path: &str) -> String {
    format!("forjar-disk-budget-{}", slug(path))
}
fn service_path(path: &str) -> String {
    format!("/etc/systemd/system/{}.service", service_name(path))
}
fn timer_path(path: &str) -> String {
    format!("/etc/systemd/system/{}.timer", service_name(path))
}
fn status_json(path: &str) -> String {
    format!("/run/forjar-disk-budget-{}.json", slug(path))
}

/// Emit an error script for an invalid declaration.
fn reject(msg: &str) -> String {
    format!("echo {} >&2; exit 1", sh_squote(&format!("ERROR: {msg}")))
}

/// Seconds after which the heartbeat is considered stale, from the cadence.
fn stale_secs(schedule: &str) -> u64 {
    let period = match schedule {
        "minutely" => 60,
        "hourly" => 3600,
        "daily" => 86400,
        "weekly" => 604_800,
        // Unknown/explicit OnCalendar expression: assume hourly for freshness.
        _ => 3600,
    };
    period * STALE_AFTER_MISSED_RUNS
}

/// Shell that sets IUSED to the used-% of inodes and prints it with `say` on stderr. It stays
/// empty when `df` gives no plain 0-100 figure, such as the `-` of a filesystem without a fixed
/// number of inodes. No limit: no shell, so a budget without one never depends on inodes.
fn read_inodes(budget: &DiskBudget, say: &str) -> String {
    let Some(n) = budget.inode_high_watermark_pct else {
        return String::new();
    };
    // With an inode target the same call also reads the inode total; IUSED stays the percentage.
    let (form, more, split) = match budget.inode_target_used_pct {
        Some(_) => (
            "%d %.0f",
            ", $(i-3)",
            "FB_ITOTAL=${IUSED#* }; IUSED=${IUSED% *}\n",
        ),
        None => ("%d", "", ""),
    };
    format!(
        "IUSED=$(df -P -i {} 2>/dev/null | awk 'NR==2{{for (i=5; i<=NF; i++) if ($i ~ /^[0-9]+%$/ && $(i-1) ~ /^[0-9]+$/ && $(i-2) ~ /^[0-9]+$/ && $(i-3) ~ /^[0-9]+$/) {{sub(/%/,\"\",$i); if (length($i) <= 3 && $i + 0 <= 100) printf \"{form}\", $i{more}; exit}}}}')\n{split}\
         {say} \"inodes_used_pct=$IUSED inode_limit_pct={n}\" >&2\n",
        sh_squote(&budget.path)
    )
}

/// The two `elif` branches that judge IUSED (no figure, at the limit), or nothing without one.
fn inode_branches(budget: &DiskBudget, unmeasured: &str, over: &str) -> String {
    budget
        .inode_high_watermark_pct
        .map_or_else(String::new, |n| {
            format!(
                "elif [ -z \"$IUSED\" ]; then {unmeasured}\n\
                 elif [ \"$IUSED\" -ge {n} ]; then {over}\n"
            )
        })
}

/// Check script: exits 0 only when the reclaim pass is installed and the disk is measured to
/// be below its high watermark. With `state: absent` it exits 0 only when nothing is installed.
/// With an inode limit, the inodes must be measured below it too.
pub fn check_script(resource: &Resource) -> String {
    let budget = match budget_of(resource) {
        Ok(b) => b,
        Err(e) => return reject(&e),
    };
    let p = sh_squote(&budget.path);
    let svc = service_path(&budget.path);
    let scr = script_path(&budget.path);
    let tmr = timer_path(&budget.path);
    if resource.state.as_deref() == Some("absent") {
        return format!(
            "if [ -f {scr} ] || [ -f {svc} ] || [ -f {tmr} ]; then echo 'present'; echo 'the reclaim script or one of its units is still installed' >&2; exit 1; fi\n\
             echo 'absent'\n"
        );
    }
    // The health boundary is the TRIGGER, not the target. Between the two lies
    // the hysteresis band, which is where a healthy machine spends most of its
    // life: reclaim has run, brought usage below the target, and usage has
    // since crept back up without yet being due for another pass. Judging
    // health against the target would report a permanently over-budget fleet
    // and train everyone to ignore it.
    let high = budget.high_watermark_pct;
    let inodes = inode_branches(
        &budget,
        "echo 'unmeasured'; exit 1",
        "echo 'over-budget'; exit 1",
    );
    let inode_gate = if inodes.is_empty() {
        inodes
    } else {
        format!(
            "{}if [ \"$USED\" -ge {high} ]; then echo 'over-budget'; exit 1\n{inodes}fi\n",
            read_inodes(&budget, "echo")
        )
    };
    let named = named::check_shell(&resource.budget);
    // `df -P` does not escape a space in the name of a source or a mount point, so the
    // columns are found by the used percentage with three numbers before it, not by position.
    format!(
        "set -u\n\
         {named}\
         if [ ! -f {scr} ] || [ ! -f {svc} ] || [ ! -f {tmr} ]; then echo 'absent'; echo 'the reclaim script or one of its units is not installed' >&2; exit 1; fi\n\
         set -- $(df -P -k {p} 2>/dev/null | awk 'NR==2{{for (i=5; i<=NF; i++) if ($i ~ /^[0-9]+%$/ && $(i-1) ~ /^-?[0-9]+$/ && $(i-2) ~ /^[0-9]+$/ && $(i-3) ~ /^[0-9]+$/) {{sub(/%/,\"\",$i); print $i, $(i-1); exit}}}}')\n\
         USED=$(awk -v v=\"${{1-}}\" 'BEGIN{{if (v ~ /^[0-9]+$/ && length(v) <= 3 && v + 0 <= 100) printf \"%d\", v}}')\n\
         echo \"used_pct=$USED free_kb=${{2-}} limit_pct={high}\" >&2\n\
         if [ -z \"$USED\" ]; then echo 'unmeasured'; exit 1; fi\n\
         {inode_gate}\
         if [ \"$USED\" -lt {high} ]; then echo 'present'; else echo 'over-budget'; exit 1; fi\n"
    )
}

/// The reaper body alone — the supported way to obtain a real preview.
///
/// #334 asked for a preview that previews. `forjar codegen --phase apply` emits
/// the INSTALLER, which grants `FORJAR_BUDGET_EXECUTE=1` and (for `sudo: true`)
/// re-elevates through `sudo bash`, so the recipe documented as a dry run
/// deleted. This emits only the pass, which defaults to dry: running it reports
/// what it would free and removes nothing.
///
/// # Errors
///
/// Returns `Err` when the declaration is not a valid budget.
pub fn reaper_script(resource: &Resource) -> Result<String, String> {
    let budget = budget_of(resource)?;
    Ok(reaper::script(
        &budget,
        &status_json(&budget.path),
        &service_name(&budget.path),
    ))
}

/// Apply script: install the reaper + timer, then run one reclaim pass.
pub fn apply_script(resource: &Resource) -> String {
    let budget = match budget_of(resource) {
        Ok(b) => b,
        Err(e) => return reject(&e),
    };
    if resource.state.as_deref() == Some("absent") {
        return remove_script(&budget);
    }

    let scr = script_path(&budget.path);
    let scr_q = sh_squote(&scr);
    let name = service_name(&budget.path);
    let body = reaper::script(&budget, &status_json(&budget.path), &name);
    let svc = units::service_unit(&scr, &budget.path);
    let tmr = units::timer_unit(&budget.schedule, &budget.path);
    let [remove_dirs, dirs_verdict] = named::apply_shell(&resource.budget, &budget.path);

    format!(
        "set -eu\n\
         {remove_dirs}\
         # -- reaper script --\n\
         mkdir -p /usr/local/sbin\n\
         NEW_SCRIPT=$(cat <<'FORJAR_REAPER_EOF'\n\
         {body}\n\
         FORJAR_REAPER_EOF\n\
         )\n\
         if [ ! -f {scr_q} ] || [ \"$NEW_SCRIPT\" != \"$(cat {scr_q} 2>/dev/null)\" ]; then\n\
         \x20 printf '%s\\n' \"$NEW_SCRIPT\" >{scr_q}\n\
         fi\n\
         chmod 0755 {scr_q}\n\
         # -- units --\n\
         {svc_install}{tmr_install}\n\
         if [ \"$SVC_CHANGED\" = \"1\" ] || [ \"$TMR_CHANGED\" = \"1\" ]; then\n\
         \x20 systemctl daemon-reload\n\
         fi\n\
         systemctl enable {name}.timer >/dev/null 2>&1 || true\n\
         # Restart (not start) so a unit-content change actually takes effect.\n\
         systemctl restart {name}.timer\n\
         # Run one pass now so `apply` converges the budget instead of merely\n\
         # scheduling it. A missed budget surfaces here, at apply time.\n\
         #\n\
         # #334: SAY WHICH MODE RAN. The reaper previews unless granted the\n\
         # opt-in, and this grant is constant script text — never read from the\n\
         # operator's environment — because `canonical_generated_script` hashes\n\
         # this string into `hash_desired_state`. An env-dependent apply script\n\
         # would make a machine's desired state depend on whoever ran forjar.\n\
         echo 'forjar: running one disk-budget reclaim pass in EXECUTE mode (this deletes)'\n\
         FORJAR_BUDGET_EXECUTE=1 {scr_q}\n\
         {dirs_verdict}",
        svc_install = units::install_unit(&service_path(&budget.path), &svc, "SVC_CHANGED"),
        tmr_install = units::install_unit(&timer_path(&budget.path), &tmr, "TMR_CHANGED"),
    )
}

/// Removal: stop the timer and delete the generated artifacts.
fn remove_script(budget: &DiskBudget) -> String {
    let name = service_name(&budget.path);
    let scr = sh_squote(&script_path(&budget.path));
    let svc = sh_squote(&service_path(&budget.path));
    let tmr = sh_squote(&timer_path(&budget.path));
    format!(
        "set -u\n\
         systemctl disable --now {name}.timer >/dev/null 2>&1 || true\n\
         rm -f {scr} {svc} {tmr}\n\
         systemctl daemon-reload || true\n"
    )
}

/// State query: publish drift-visible health classes.
///
/// Only CLASSES go to stdout (which is what gets hashed into drift): raw free
/// bytes move constantly, so hashing them would report every machine as drifted
/// on every run and train everyone to ignore drift. The classes are stable
/// while the machine is healthy and flip exactly when it stops being healthy.
/// Raw numbers go to stderr for operators.
pub fn state_query_script(resource: &Resource) -> String {
    let budget = match budget_of(resource) {
        Ok(b) => b,
        Err(e) => return reject(&e),
    };
    let p = sh_squote(&budget.path);
    let status = sh_squote(&status_json(&budget.path));
    let name = service_name(&budget.path);
    // Must match the reaper's own tier logic exactly, or `forjar drift` and the
    // status file disagree about the same machine in the hysteresis band.
    let high = budget.high_watermark_pct;
    let crit = budget.critical_free_gb;
    let read_inodes = read_inodes(&budget, "echo");
    // Critical and byte pressure come first, also when the inode figure cannot be read.
    let inodes = inode_branches(
        &budget,
        "echo 'disk_budget_tier=unmeasured'",
        "echo 'disk_budget_tier=pressure'",
    );
    let stale_min = stale_secs(&budget.schedule) / 60;
    let scr = script_path(&budget.path);
    let svc = service_path(&budget.path);
    let tmr = timer_path(&budget.path);
    let named = named::state_shell(&resource.budget);

    format!(
        "set -u\n\
         {named}\
         set -- $(df -P -k {p} 2>/dev/null | awk 'NR==2{{gsub(/%/,\"\",$5); print $5, $4}}')\n\
         # FAIL CLOSED, as the reaper does: a figure that is not a plain integer is\n\
         # UNMEASURED, never 0 (0 read as ok). Use% is 0-100; Available is KB, a\n\
         # negative figure is 0, and at most 15 digits are accepted.\n\
         USED=$(awk -v v=\"${{1-}}\" 'BEGIN{{if (v ~ /^[0-9]+$/ && length(v) <= 3 && v + 0 <= 100) printf \"%d\", v}}')\n\
         FREEKB=$(awk -v v=\"${{2-}}\" 'BEGIN{{neg = (substr(v, 1, 1) == \"-\"); if (neg) v = substr(v, 2); if (v ~ /^[0-9]+$/ && length(v) <= 15) printf \"%d\", (neg ? 0 : v)}}')\n\
         FREEGB=\"\"\n\
         if [ -n \"$FREEKB\" ]; then FREEGB=$((FREEKB / 1024 / 1024)); fi\n\
         {read_inodes}\
         if [ -z \"$USED\" ] || [ -z \"$FREEGB\" ]; then echo 'disk_budget_tier=unmeasured'\n\
         elif [ \"$FREEGB\" -lt {crit} ]; then echo 'disk_budget_tier=critical'\n\
         elif [ \"$USED\" -ge {high} ]; then echo 'disk_budget_tier=pressure'\n\
         {inodes}\
         else echo 'disk_budget_tier=ok'; fi\n\
         echo \"disk_budget_installed=$([ -f {scr} ] && echo yes || echo no)\"\n\
         # Hash the DEPLOYED reaper. Without this, the state hash is computed\n\
         # only from runtime classes, so regenerating the script (a forjar\n\
         # upgrade, an edited reclaim rule) is invisible: `apply` reports\n\
         # \"unchanged\" and the machine keeps running the OLD reaper forever.\n\
         # That is the same silent-desync this resource exists to eliminate.\n\
         echo \"disk_budget_script_sha=$( (sha256sum {scr} 2>/dev/null || echo missing) | awk '{{print $1}}')\"\n\
         echo \"disk_budget_unit_sha=$( (sha256sum {svc} 2>/dev/null || echo missing) | awk '{{print $1}}')\"\n\
         echo \"disk_budget_timer_sha=$( (sha256sum {tmr} 2>/dev/null || echo missing) | awk '{{print $1}}')\"\n\
         # `systemctl is-active`/`is-failed` PRINT a state and still exit non-zero\n\
         # for most states, so `$(... || echo unknown)` captures BOTH and emits a\n\
         # stray second line into the drift-hashed output. Take the first line\n\
         # and default only when it is genuinely empty.\n\
         TMR_STATE=\"$(systemctl is-active {name}.timer 2>/dev/null | head -1)\"\n\
         UNIT_STATE=\"$(systemctl is-failed {name}.service 2>/dev/null | head -1)\"\n\
         echo \"disk_budget_timer=${{TMR_STATE:-unknown}}\"\n\
         echo \"disk_budget_unit=${{UNIT_STATE:-unknown}}\"\n\
         HE=\"$(sed -n 's/.*\"health\":\"\\([a-z][a-z]*\\)\".*/\\1/p' {status} 2>/dev/null | head -1)\"\n\
         RB=\"$(sed -n 's/.*\"reclaimed_bytes\":\\([0-9][0-9]*\\).*/\\1/p' {status} 2>/dev/null | head -1)\"\n\
         AGED=\"$(find {status} -mmin +{stale_min} 2>/dev/null)\"\n\
         if [ ! -f {status} ]; then echo 'disk_budget_heartbeat=missing'\n\
         elif [ -n \"$AGED\" ]; then echo 'disk_budget_heartbeat=stale'\n\
         else echo 'disk_budget_heartbeat=fresh'; fi\n\
         echo \"disk_budget_health=${{HE:-unknown}}\"\n\
         # raw, volatile values -> stderr only (never drift-hashed)\n\
         echo \"disk_budget_used_pct=$USED disk_budget_free_gb=$FREEGB disk_budget_last_reclaimed=${{RB:-0}}\" >&2\n"
    )
}
