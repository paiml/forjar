#!/usr/bin/env bash
# No self-hosted job may use `Swatinem/rust-cache` (or a wrapper of it) on the
# fleet's SHARED $CARGO_HOME, and no `actions/cache` step of a self-hosted job
# may name a shared ~/.cargo, or a CARGO_HOME the job did not make private.
#
# WHY actions/cache IS HERE TOO
#
# Its RESTORE writes to the literal `path:`. A private CARGO_HOME does not move
# `~/.cargo/registry`: the job gets nothing from such a restore, and it rewrites
# crate sources under every other build on the machine.
#
# WHY THE RULE CHANGED (paiml/infra#775, 2026-09-19)
#
# This lint used to say: every `Swatinem/rust-cache@v2` use must set
# `cache-bin: "false"`. That was the mitigation from paiml/infra#208, and it was
# wrong — not incomplete, wrong, in a way that made this file bless the hazard
# it was written to stop.
#
# `cache-bin: false` skips `cleanBin` and nothing else. rust-cache's save step
# also runs `cleanRegistry`, unconditionally, which deletes
# ${CARGO_HOME}/registry/src — the extracted crate sources every OTHER job on
# the box is compiling from at that moment. All 16 intel-clean-room-* runners
# share HOME=/home/noah, so that directory is shared by every concurrent job.
#
# Measured on intel 2026-09-19: eight rust-cache save steps in 100 minutes, the
# birth time of every crate directory under the shared registry pinned to the
# second one of them finished, and an infra `cargo kani` build killed mid-crate
# with `could not parse/generate dep info at .../serde_core-<hash>.d: No such
# file or directory`. The step that killed it carried `cache-bin: "false"`. That
# error message is what aprender#2822 attributes to the ci-reaper, which had
# last run 27 minutes earlier.
#
# WHAT EXONERATES A USE, AND WHAT DOES NOT
#
# Only a job-private CARGO_HOME. It is the only thing that moves the SOURCES out
# of the shared directory. `--target-dir`, `cargo install --root` and a fresh
# $HOME do NOT: cargo reads crate sources from $CARGO_HOME whatever the target
# dir is, so a job that writes nothing shared is still compiling out of a
# directory another job's save step can delete underneath it. Measured example:
# paiml-implement's t12 install leg runs in a fresh $HOME and deliberately hands
# its legs the real shared CARGO_HOME, so it is fully exposed.
#
# On a persistent runner the shared ~/.cargo persists between jobs by itself, so
# a job gains nothing by caching it. The remedy for rust-cache on the shared
# CARGO_HOME is to delete the step.
#
# WHY THIS REPO IN PARTICULAR
#
# rmedia hit the bin half FOUR TIMES. #283 fixed one of two call sites in one
# file and #289 then moved the other onto the fleet, deleting cargo mid-run.
# This lint was written then, and it encoded the mitigation rather than the
# hazard — so for a month it certified five steps that were deleting the shared
# registry, and one of them killed an infra build on 2026-09-19.
#
# WHY THE DENOMINATOR IS PRINTED AND ZERO USES IS NOT AUTOMATICALLY OK
#
# The previous version's pass line was "(N rust-cache use(s) across M workflows,
# all guarded)". With the action deleted everywhere, N is 0 and the old check
# passes having verified nothing — the vacuity this fleet is bitten by roughly
# once a month. So this version reports what it SCANNED (workflows, and
# self-hosted jobs among them) and refuses to pass on a zero denominator of
# either. `--selftest` proves it can still reject.
set -uo pipefail

# The actions that cache $CARGO_HOME. `setup-rust-toolchain` wraps rust-cache
# and its `cache:` input defaults to true, so an unconfigured use prunes and
# deletes exactly as a bare one does — and `cache-bin: false` does not turn it
# off either.
CACHE_ACTIONS='Swatinem/rust-cache|actions-rust-lang/setup-rust-toolchain'

usage() { printf 'usage: lint-rust-cache-guard.sh [--selftest]\n'; }

# HERE-STRINGS, NOT `printf ... | grep -q`, AND THIS IS LOAD-BEARING.
#
# Under `set -o pipefail`, `grep -q` exits at the first match and SIGPIPEs the
# writer, so the PIPELINE's status can be 141 even though the test matched —
# which makes a membership test answer the opposite of the truth, silently.
# rmedia bans the shape repo-wide (falsify-pipefail-contains.sh) and its CI
# caught this very file on the first run of the sibling copy of this lint. A lint that reports a wrong answer
# about a fleet-destroying step is worse than no lint, so the shape is gone
# rather than worked around.

# PER JOB, NOT PER FILE (review round 1 on forjar#589). The first version asked
# "does this FILE have a self-hosted job?" and "is a private CARGO_HOME declared
# ANYWHERE in the file?" — so one job's private CARGO_HOME exonerated a second
# self-hosted job that had none, and a hosted job's cache was flagged because a
# self-hosted job shared its file. Both are wrong verdicts about a real job.
#
# classify_jobs reads one comment-stripped workflow and prints, per job:
#   JOB <name> <selfhosted 0|1>
#   USE <line> <exonerated 0|1>      one per cache-action step in that job
#   HOME <line>                      an actions/cache path naming a shared ~/.cargo
#   OWN <line>                       one naming CARGO_HOME with no private one set
# A job is self-hosted unless its runs-on names ONLY a hosted image
# (ubuntu-/macos-/windows-): an expression or a label list this cannot classify
# counts as self-hosted, because the cost of a false negative is the fleet.
# Exonerated means a non-shared CARGO_HOME at workflow `env:`, at the job's own
# `env:`, or in the cache step's own `env:` — the three places the value can
# actually reach the action. A CARGO_HOME on a DIFFERENT step does not reach it
# and does not count.
classify_jobs() { # stdin: workflow text (comments stripped quote-aware inside awk)
    awk -v ACTIONS="$CACHE_ACTIONS" '
    function ind(s) { match(s, /^ */); return RLENGTH }
    function isdash(s) { return (s ~ /^ *-([ \t]|$)/) }
    function unanchor(v) { while (v ~ /^(&[^ \t]+|![^ \t]*)([ \t]+|$)/) sub(/^(&[^ \t]+|![^ \t]*)([ \t]+|$)/, "", v); return v }
    function key(s,   t) {
        t = s
        sub(/^ *(-([ \t]+|$))?/, "", t)
        t = unanchor(t)
        if (t ~ /^"[^"]+"[ \t]*:/) { sub(/^"/, "", t); sub(/"[ \t]*:/, ":", t) }
        else if (t ~ /^\047[^\047]+\047[ \t]*:/) { sub(/^\047/, "", t); sub(/\047[ \t]*:/, ":", t) }
        else if (t ~ /^[A-Za-z0-9_.-]+[ \t]+:([ \t]|$)/) { sub(/[ \t]+:/, ":", t) }
        return t
    }
    # strip_comment(s): strip YAML `# ...` comments outside single- and
    # double-quoted scalars, handling \" / \\ and '' escapes.
    function strip_comment(s,   n, idx, c, prev, q, res) {
        n = length(s); q = ""; prev = ""
        for (idx = 1; idx <= n; idx++) {
            c = substr(s, idx, 1)
            if (q == "\"") {
                if (c == "\\") { idx++; prev = ""; continue }
                if (c == "\"") q = ""
            } else if (q == "\047") {
                if (c == "\047") {
                    if (substr(s, idx + 1, 1) == "\047") { idx++; prev = ""; continue }
                    q = ""
                }
            } else {
                if (c == "#" && (idx == 1 || prev == " " || prev == "\t")) {
                    if (idx == 1) return ""
                    res = substr(s, 1, idx - 1)
                    sub(/[ \t]+$/, "", res)
                    return res
                }
                if ((c == "\"" || c == "\047") && (idx == 1 || prev ~ /[ \t,:{[-]/)) q = c
            }
            prev = c
        }
        return s
    }
    # flow_delta(s): net change in unquoted flow collection brackets ({,[ vs },]).
    function flow_delta(s,   n, idx, c, prev, q, d) {
        n = length(s); q = ""; prev = ""; d = 0
        for (idx = 1; idx <= n; idx++) {
            c = substr(s, idx, 1)
            if (q == "\"") {
                if (c == "\\") { idx++; prev = ""; continue }
                if (c == "\"") q = ""
            } else if (q == "\047") {
                if (c == "\047") {
                    if (substr(s, idx + 1, 1) == "\047") { idx++; prev = ""; continue }
                    q = ""
                }
            } else {
                if ((c == "\"" || c == "\047") && (idx == 1 || prev ~ /[ \t,:{[-]/)) q = c
                else if (c == "{" || c == "[") d++
                else if (c == "}" || c == "]") d--
            }
            prev = c
        }
        return d
    }
    function shared(v) {
        gsub(/^[ \t]+/, "", v)
        v = unanchor(v)
        gsub(/^[ \t"\047]+|[ \t"\047]+$/, "", v)
        gsub(/\/+/, "/", v)
        while (v ~ /\/\.\//) gsub(/\/\.\//, "/", v)
        while (v ~ /\/[^\/]+\/\.\.(\/|$)/ || v ~ /^\/\.\.(\/|$)/) { if (v ~ /\/[^\/]+\/\.\.(\/|$)/) sub(/\/[^\/]+\/\.\.(\/|$)/, "/", v); else sub(/^\/\.\.(\/|$)/, "/", v) }
        if (v ~ /^(null|Null|NULL|~|[|>].*|\*.*)$/) return 1
        return (v == "" || v ~ /^(~|\$\{?HOME\}?|\$\{\{[ \t]*[Ee][Nn][Vv][ \t]*\.[ \t]*[Hh][Oo][Mm][Ee][ \t]*\}\}|\$\{\{[ \t]*[Ee][Nn][Vv][ \t]*\[[ \t]*["\047][Hh][Oo][Mm][Ee]["\047][ \t]*\][ \t]*\}\}|\/root|\/home\/[^\/]+|\/Users\/[^\/]+)\/\.cargo/)
    }
    # hosted(v): a runs-on value (scalar, flow list, or several items) is hosted
    # only if EVERY item is a hosted image. One custom label makes the job
    # self-hosted. An empty value has no items and is not hosted here.
    function hosted(v,   n, a, i, ok) {
        gsub(/[][,]/, " ", v); gsub(/&[^ \t]*/, "", v); gsub(/(^|[ \t])![^ \t]*/, " ", v); gsub(/["\047]/, "", v)
        n = split(tolower(v), a, /[ \t]+/); ok = 0
        for (i = 1; i <= n; i++) {
            if (a[i] == "") continue
            ok = 1
            if (a[i] !~ /^(ubuntu|macos|windows)-/ || a[i] ~ /self-hosted|clean-room/) return 0
        }
        return ok
    }
    # qdone(s, q): does s (the text after an opening quote) close the scalar? A
    # backslash escapes the next character in a double-quoted scalar; '' escapes
    # a single quote in a single-quoted one.
    function qdone(s, q) { if (q == "\"") { while (s ~ /\\./) sub(/\\./, "", s); return (s ~ /"/) }; gsub(/\047\047/, "", s); return (s ~ /\047/) }
    # flow_use(s): 1 if an inline {uses: X} or [uses: X] item (outside quoted
    # string values) is a cache action or cannot be resolved.
    function flow_use(s, re,   n, idx, c, prev, q, rest, val) {
        n = length(s); q = ""; prev = ""
        for (idx = 1; idx <= n; idx++) {
            c = substr(s, idx, 1)
            if (q == "\"") {
                if (c == "\\") { idx++; prev = ""; continue }
                if (c == "\"") q = ""
            } else if (q == "\047") {
                if (c == "\047") {
                    if (substr(s, idx + 1, 1) == "\047") { idx++; prev = ""; continue }
                    q = ""
                }
            } else {
                if ((c == "\"" || c == "\047") && (idx == 1 || prev ~ /[ \t,:{[-]/)) {
                    q = c
                } else if (c == "{" || c == "," || c == "[") {
                    rest = substr(s, idx + 1)
                    if (match(rest, /^[ \t]*((&[^] \t,:}]+|![^] \t,:}]*)[ \t]+)*["\047]?uses["\047]?[ \t]*:/)) {
                        val = substr(rest, RLENGTH + 1)
                        sub(/[]},].*$/, "", val)
                        gsub(/^[ \t]+/, "", val)
                        val = unanchor(val)
                        gsub(/^[ \t"\047]+|[ \t"\047]+$/, "", val)
                        if (val == "" || val ~ /^[|>*]/ || tolower(val) ~ re) return 1
                    }
                }
            }
            prev = c
        }
        return 0
    }
    # check_path(s): one line of an actions/cache `path:` input. s_home: it names
    # a shared ~/.cargo. s_own: it names the CARGO_HOME of the job. A `!` line
    # excludes, so it restores nothing.
    function check_path(s) {
        gsub(/\/+/, "/", s)
        while (s ~ /\/\.\//) gsub(/\/\.\//, "/", s)
        if (s ~ /^[ \t]*["\047]?!/) return
        if (s ~ /(^|[ \t"\047:{[,])(~|\$\{?HOME\}?|\$\{\{[ \t]*[Ee][Nn][Vv][ \t]*\.[ \t]*[Hh][Oo][Mm][Ee][ \t]*\}\}|\$\{\{[ \t]*[Ee][Nn][Vv][ \t]*\[[ \t]*["\047][Hh][Oo][Mm][Ee]["\047][ \t]*\][ \t]*\}\}|\/root|\/home\/[^\/]+|\/Users\/[^\/]+)\/\.cargo($|[\/ \t"\047,}\]])/) s_home = NR
        if (toupper(s) ~ /(ENV[ \t]*(\.[ \t]*|\[[ \t]*["\047])|\$\{?)CARGO_HOME/) s_own = NR
    }
    function end_step() {
        if (s_uses) printf "USE %d %d\n", s_uses, (wf_priv || j_priv || s_priv)
        if (s_cache && s_home) printf "HOME %d\n", s_home
        if (s_cache && s_own && !(wf_priv || j_priv || s_priv)) printf "OWN %d\n", s_own
        s_uses = 0; s_cache = 0; s_home = 0; s_own = 0; s_priv = 0; in_senv = 0; senv_ind = -1; skcol = -1; in_with = 0; path_col = -1
    }
    function end_job() { end_step(); if (job != "") printf "JOB %s %d\n", job, (ro_seen ? !ro_hosted : 1); job = ""; j_priv = 0; pind = -1; ro_seen = 0; ro_hosted = 1; ro_items = ""; in_jenv = 0; in_steps = 0; in_ro = 0; stepdash = -1; flow_depth = 0; steps_flow = 0 }
    BEGIN { actions_re = "^(" tolower(ACTIONS) ")"; cache_re = "^actions\\/cache(\\/(restore|save))?@"; jobs_ind = -1; pind = -1; senv_ind = -1; skcol = -1; bs_ind = -1; path_col = -1; qopen = 0; flow_depth = 0; steps_flow = 0 }
    {
        line = $0
        sub(/\r$/, "", line)   # CRLF workflows: a trailing CR must not hide a key
        # A quoted scalar left open across lines owns every line until it closes,
        # whatever their indent (and `#` inside it is content, not a comment).
        if (qopen) { if (path_col >= 0) check_path(line); if (qdone(line, qch)) qopen = 0; next }
        line = strip_comment(line)
        if (line ~ /^[ \t]*$/) next
        i = ind(line); k = key(line)
        # Every line deeper than `path:` is part of its value (block or plain).
        if (path_col >= 0) { if (i > path_col) { check_path(line); next }; path_col = -1 }
        # A block scalar (key: |  or  key: >) owns every deeper line: its text is
        # content, never keys, so a CARGO_HOME: inside NOTE: | exonerates nothing.
        if (bs_ind >= 0) { if (i > bs_ind) next; bs_ind = -1 }
        # Any non-empty scalar value owns its deeper lines: YAML forbids a child
        # under `key: value`, so those lines are continuation text, never keys.
        # A flow collection ([ or {, including `- { ...`) is parsed by its own
        # branches and never sets bs_ind.
        v = k; sub(/^[^:]*:[ \t]*/, "", v); v = unanchor(v)
        was_flow = (flow_depth > 0)
        if (was_flow || k ~ /^[{[]/ || (k ~ /:/ && v ~ /^[{[]/)) {
            flow_depth += flow_delta(k)
            if (flow_depth < 0) flow_depth = 0
        }
        if (!was_flow && k !~ /^[{[]/ && k ~ /:/ && v != "" && v !~ /^[{[]/) {
            kc = i; if (match(line, /^ *-[ \t]+/)) kc = RLENGTH; bs_ind = kc
            if (v ~ /^"/ && !qdone(substr(v, 2), "\"")) { qopen = 1; qch = "\"" }
            else if (v ~ /^\047/ && !qdone(substr(v, 2), "\047")) { qopen = 1; qch = "\047" }
        }
        if (i == 0) {
            end_job(); in_jobs = (k ~ /^jobs:/); in_wfenv = (k ~ /^env:/); jobs_ind = -1; flow_depth = 0; steps_flow = 0; next
        }
        if (in_wfenv) { if (k ~ /^CARGO_HOME:/) { v = k; sub(/^CARGO_HOME:/, "", v); if (!shared(v)) wf_priv = 1 }; next }
        if (!in_jobs) next
        if (jobs_ind < 0) jobs_ind = i   # first child line of jobs: fixes the job indent
        if (!was_flow && i == jobs_ind && k ~ /^["\047]?[A-Za-z0-9_.-]+["\047]?:[ \t]*([&!][^ \t]*[ \t]*)*$/) { end_job(); job = k; sub(/:.*/, "", job); gsub(/["\047]/, "", job); jind = i; pind = -1; next }
        if (job == "") next
        if (pind < 0 && i > jind) pind = i
        # An open flow runs-on list ([ubuntu-latest,) or open flow steps list
        # continues even at the job-key column: those lines are items, not keys.
        ro_t = ro_items; sub(/^[ \t]+/, "", ro_t)
        ro_open = (in_ro && ((ro_t ~ /^\[/ && (ro_t !~ /\]/ || was_flow)) || (ro_t == "" && k ~ /^\[/)))
        was_sflow = (steps_flow > 0)
        steps_open = (in_steps && (was_sflow || (stepdash < 0 && k ~ /^\[/)))
        if (i == pind && !((in_steps || in_ro) && isdash(line)) && !ro_open && !steps_open) {   # an indentless steps: list has dash items at pind
            end_step(); in_jenv = 0; in_steps = 0; in_ro = 0; stepdash = -1; steps_flow = 0
            if (k ~ /^env:/) { in_jenv = 1; next }
            if (k ~ /^steps:/) {
                in_steps = 1; stepdash = -1; steps_flow = 0
                if (v ~ /^[{[]/) {
                    if (flow_use(v, actions_re)) printf "USE %d %d\n", NR, (wf_priv || j_priv)
                    if (flow_use(v, cache_re)) s_cache = 1
                    if (v ~ /path["\047]?[ \t]*:/) check_path(v)
                    steps_flow = flow_delta(v); if (steps_flow < 0) steps_flow = 0
                }
                next
            }
            if (k ~ /^runs-on:/) {
                ro_seen = 1
                # An empty value or an open flow list ([ubuntu-latest,) continues on
                # deeper lines: accumulate all items before deciding hosted().
                if (v == "" || (v ~ /^\[/ && (v !~ /\]/ || flow_depth > 0))) {
                    in_ro = 1; ro_items = v; ro_hosted = hosted(v)
                } else {
                    ro_hosted = hosted(v)
                }
            }
            next
        }
        if (in_ro) {
            ro_items = (ro_items == "" ? k : ro_items " " k)
            ro_hosted = hosted(ro_items)
            next
        }
        if (in_jenv) { if (k ~ /^CARGO_HOME:/) { v = k; sub(/^CARGO_HOME:/, "", v); if (!shared(v)) j_priv = 1 }; next }
        if (in_steps) {
            if (isdash(line) && stepdash < 0) stepdash = i
            if (isdash(line) && i == stepdash) {
                end_step()
                steps_flow = 0
                if (k != "" && k !~ /^[{[]/ && match(line, /^ *-[ \t]+[^ \t]/)) skcol = RLENGTH - 1
            }
            # A bare dash (no key on its line, or only anchor/tag properties) takes
            # its key column from the first child line, not from a fixed offset.
            if (skcol < 0 && stepdash >= 0 && i > stepdash && !isdash(line) && k != "" && k !~ /^[{[]/) skcol = i
            if (in_senv && i <= senv_ind) in_senv = 0
            in_flow_step = (was_sflow || (isdash(line) && i == stepdash && k ~ /^[{[]/) || (skcol < 0 && !isdash(line) && k ~ /^[{[]/))
            flow_emitted = 0
            if (in_flow_step) {
                if (flow_use(k, actions_re)) { printf "USE %d %d\n", NR, (wf_priv || j_priv); flow_emitted = 1 }
                if (flow_use(k, cache_re)) s_cache = 1
                steps_flow += flow_delta(k)
                if (steps_flow < 0) steps_flow = 0
            }
            if (!flow_emitted && k ~ /^uses:[ \t]*/) {
                uval = k; sub(/^uses:[ \t]*/, "", uval)
                if (in_flow_step) sub(/[]},].*$/, "", uval)
                gsub(/^[ \t]+/, "", uval)
                uval = unanchor(uval)
                gsub(/^[ \t"\047]+|[ \t"\047]+$/, "", uval)
                # An unresolvable value (empty = multiline plain, a block scalar
                # indicator, or an alias) cannot be proven hosted: it is a use.
                if (uval == "" || uval ~ /^[|>*]/ || tolower(uval) ~ actions_re) {
                    if (in_flow_step && s_uses) end_step()
                    s_uses = NR
                }
                if (tolower(uval) ~ cache_re) s_cache = 1
            }
            # The `path:` under the `with:` of this step, block or flow.
            if (k ~ /^with:/ && ((isdash(line) && i == stepdash) || (!isdash(line) && i == skcol))) { in_with = 1; with_ind = skcol }
            else if (in_with && i <= with_ind) in_with = 0
            if (in_with && i > with_ind && k ~ /^path[ \t]*:/) { path_col = i; pv = k; sub(/^path[ \t]*:/, "", pv); check_path(pv) }
            else if ((was_flow || k ~ /^[{[]/ || v ~ /^[{[]/) && k ~ /path["\047]?[ \t]*:/) check_path(k)
            # A step own env: is either the dash line (dash env, whose keys sit
            # at skcol) or a non-dash key at the step column (skcol). A deeper
            # env: or a nested dash item under with: exonerates nothing.
            if (k ~ /^env:[ \t]*$/ && isdash(line) && i == stepdash) { in_senv = 1; senv_ind = skcol; next }
            if (k ~ /^env:[ \t]*$/ && !isdash(line) && i == skcol) { in_senv = 1; senv_ind = i; next }
            if (in_senv && i > senv_ind && k ~ /^CARGO_HOME:/) { v = k; sub(/^CARGO_HOME:/, "", v); if (!shared(v)) s_priv = 1 }
        }
    }
    END { end_job() }'
}

scan() { # $1 = directory holding .github/workflows
    local root="$1" wf out kind a b
    local scanned=0 selfhosted=0 uses=0 paths=0 failed=0
    for wf in "$root"/.github/workflows/*.yml "$root"/.github/workflows/*.yaml; do
        [ -e "$wf" ] || [ -L "$wf" ] || continue
        [ -d "$wf" ] && continue
        if [ ! -f "$wf" ] || [ ! -r "$wf" ]; then
            printf 'ERROR: %s is unreadable — refusing to skip an unmeasured workflow\n' "$wf" >&2
            return 1
        fi
        scanned=$((scanned + 1))
        if ! out=$(classify_jobs < "$wf"); then
            printf 'ERROR: failed to scan %s — unmeasured is not clean\n' "$wf" >&2
            return 1
        fi
        # USE lines precede their job's JOB line; hold them until the verdict on the job.
        local pending="" homes="" owns=""
        while read -r kind a b; do
            case "$kind" in
                USE) pending="$pending $a:$b" ;;
                HOME) homes="$homes $a" ;;
                OWN) owns="$owns $a" ;;
                JOB)
                    if [ "$b" = 1 ]; then
                        selfhosted=$((selfhosted + 1))
                        for u in $pending; do
                            uses=$((uses + 1))
                            [ "${u#*:}" = 1 ] && continue
                            failed=1
                            printf 'ERROR: %s:%s (job `%s`) uses a $CARGO_HOME cache action on a self-hosted job.\n' "$wf" "${u%%:*}" "$a"
                            printf '       Its save step deletes ${CARGO_HOME}/registry/src — the crate sources\n'
                            printf '       every other job on the box is compiling from (paiml/infra#775).\n'
                            printf '       cache-bin: "false" does NOT prevent this; it skips cleanBin only.\n'
                            printf '       Remedy: delete the step, or give the job a private CARGO_HOME.\n'
                        done
                        for u in $homes; do
                            paths=$((paths + 1)); failed=1
                            printf 'ERROR: %s:%s (job `%s`) has an actions/cache path on a self-hosted job that names a shared ~/.cargo.\n' "$wf" "$u" "$a"
                            printf '       A restore rewrites crate sources under every other build on the machine,\n'
                            printf '       whatever CARGO_HOME this job set.\n'
                            printf '       Remedy: cache ${{ env.CARGO_HOME }}/... with a private CARGO_HOME.\n'
                        done
                        for u in $owns; do
                            paths=$((paths + 1)); failed=1
                            printf 'ERROR: %s:%s (job `%s`) has an actions/cache path on a self-hosted job that names CARGO_HOME,\n' "$wf" "$u" "$a"
                            printf '       but no private CARGO_HOME is set, so it is the shared one.\n'
                        done
                    fi
                    pending=""; homes=""; owns="" ;;
            esac
        done <<<"$out"
    done

    # Two floors, because two different breakages produce a silent pass: no
    # workflows at all (wrong cwd, bad glob) and no self-hosted JOBS among them
    # (a runs-on matcher that stopped matching). Either one is a NO-GO.
    if [ "$scanned" -eq 0 ]; then
        printf 'ERROR: scanned 0 workflows — refusing to pass vacuously\n' >&2
        return 1
    fi
    if [ "$selfhosted" -eq 0 ]; then
        printf 'ERROR: 0 self-hosted jobs in %d workflows — this repo runs on the fleet,\n' "$scanned" >&2
        printf '       so a zero here means the runs-on matcher is broken, not that the fleet\n' >&2
        printf '       is unused. Refusing to pass vacuously.\n' >&2
        return 1
    fi
    if [ "$failed" -ne 0 ]; then
        printf 'lint-rust-cache-guard: FAIL (%d use(s), %d bad actions/cache path(s) in %d self-hosted job(s) across %d workflow(s))\n' \
            "$uses" "$paths" "$selfhosted" "$scanned" >&2
        return 1
    fi
    printf 'lint-rust-cache-guard: OK (%d $CARGO_HOME cache use(s) in %d self-hosted job(s) across %d workflow(s))\n' \
        "$uses" "$selfhosted" "$scanned"
    return 0
}

# --selftest: prove the instrument can still REJECT, and that the exoneration
# works. A lint whose corpus is a repo that has already been fixed is a lint
# nobody has seen fail — which is indistinguishable from one that cannot.
selftest() {
    local tmp rc=0 ncase=0
    tmp="$(mktemp -d)" || { printf 'selftest: no temp dir\n' >&2; return 2; }
    trap 'if [ -n "${tmp:-}" ] && [ -d "${tmp:-}" ]; then rm -rf "${tmp:?}"; fi' RETURN
    mkdir -p "$tmp/bad/.github/workflows" "$tmp/good/.github/workflows" \
             "$tmp/hosted/.github/workflows" "$tmp/private/.github/workflows"

    cat > "$tmp/bad/.github/workflows/ci.yml" <<'YML'
on: [push]
jobs:
  test:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
        with:
          cache-bin: "false"
      - run: cargo test
YML
    cat > "$tmp/good/.github/workflows/ci.yml" <<'YML'
on: [push]
jobs:
  test:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
YML
    cat > "$tmp/hosted/.github/workflows/ci.yml" <<'YML'
on: [push]
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: Swatinem/rust-cache@v2
      - run: cargo test
YML
    cat > "$tmp/private/.github/workflows/ci.yml" <<'YML'
on: [push]
jobs:
  test:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: ${{ github.workspace }}/.cargo-home
    steps:
      - uses: Swatinem/rust-cache@v2
      - run: cargo test
YML

    # 1. the shape that shipped for a month must be REJECTED, cache-bin and all
    if scan "$tmp/bad" >/dev/null 2>&1; then
        printf '  FAIL a self-hosted rust-cache with cache-bin: "false" was accepted\n'; rc=1
    else
        printf '  ok   a self-hosted rust-cache is rejected even with cache-bin: "false"\n'
    fi
    # 2. and the fixed shape must PASS — a lint that only ever fails is no lint
    if scan "$tmp/good" >/dev/null 2>&1; then
        printf '  ok   a self-hosted workflow with no cache action passes\n'
    else
        printf '  FAIL a clean self-hosted workflow was rejected\n'; rc=1
    fi
    # 3. a hosted runner has an ephemeral $HOME: out of scope, and the
    #    self-hosted floor must then refuse to report a verdict at all
    if scan "$tmp/hosted" >/dev/null 2>&1; then
        printf '  FAIL a repo with no self-hosted job reported a pass instead of NO-GO\n'; rc=1
    else
        printf '  ok   no self-hosted job -> NO-GO, never a vacuous pass\n'
    fi
    # 4. the one exoneration
    if scan "$tmp/private" >/dev/null 2>&1; then
        printf '  ok   a job-private CARGO_HOME is exonerated\n'
    else
        printf '  FAIL a job-private CARGO_HOME was rejected\n'; rc=1
    fi

    # 5-12: one fixture per SHAPE, after review round 1 found the file-level
    # version wrong in three of them (5, 6, 7). Each is a whole workflow.
    case_scan() { # $1 name, $2 want pass|fail, stdin = workflow
        ncase=$((ncase + 1))
        mkdir -p "$tmp/c/$1/.github/workflows"; cat > "$tmp/c/$1/.github/workflows/ci.yml"
        # A fail case must be a real per-job ERROR, not a NO-GO (a classifier that
        # finds no self-hosted job also exits non-zero, which masked broken cases).
        local got=fail out; out=$(scan "$tmp/c/$1" 2>&1) && got=pass
        if [ "$got" = fail ]; then case "$out" in *'cache action on a self-hosted job'*|*'cache path on a self-hosted job'*) ;; *) got=no-error ;; esac; fi
        if [ "$got" = "$2" ]; then printf '  ok   %s -> %s\n' "$1" "$2"; else printf '  FAIL %s -> %s, wanted %s\n' "$1" "$got" "$2"; rc=1; fi
    }
    case_scan 'two-self-hosted-jobs-only-one-private' fail <<'YML'
on: [push]
jobs:
  a:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: ${{ github.workspace }}/../cargo-home-a
    steps:
      - uses: Swatinem/rust-cache@v2
  b:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'indentless-runs-on-list-with-self-hosted-is-scanned' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on:
    - self-hosted
    - clean-room
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'anchored-shared-cargo-home-is-not-private' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: &ch /root/.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'github-expr-env-home-upper-case-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: ${{ ENV.HOME }}/.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'nested-dash-env-under-with-is-not-a-step-env' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - with:
          list:
            - env:
                CARGO_HOME: /srv/cargo
        uses: Swatinem/rust-cache@v2
YML
    case_scan 'four-space-dash-uses-is-scanned' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
    -   uses: Swatinem/rust-cache@v2
YML
    case_scan 'double-slash-shared-cargo-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: /root//.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'hosted-first-then-self-hosted-runs-on-list-is-self-hosted' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on:
    - ubuntu-latest
    - self-hosted
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'bare-dash-step-does-not-inherit-a-private-home' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - env:
          CARGO_HOME: /srv/cargo
        run: true
      -
        uses: Swatinem/rust-cache@v2
YML
    case_scan 'null-cargo-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: null
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'block-scalar-cargo-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: |
        /srv/cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'dot-segment-cargo-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: /root/./.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'tagged-job-mapping-is-scanned' fail <<'YML'
on: [push]
jobs:
  a:
    runs-on: ubuntu-latest
    steps:
      - run: true
  t: !!map
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'repeated-dot-segments-cargo-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: /root/././.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'anchored-and-tagged-job-after-a-private-job-is-scanned' fail <<'YML'
on: [push]
jobs:
  a:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: /srv/cargo
    steps:
      - uses: Swatinem/rust-cache@v2
  t: &t !!map
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'anchored-runs-on-over-a-self-hosted-list-is-self-hosted' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: &ubuntu-runner
    - self-hosted
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'tab-dash-step-env-does-not-leak-into-later-keys' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      -	env:
          FOO: bar
        with:
          CARGO_HOME: /srv/cargo
        uses: Swatinem/rust-cache@v2
YML
    case_scan 'anchored-runs-on-list-names-the-self-hosted-job' fail <<'YML'
on: [push]
jobs:
  ok:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: /srv/cargo
    steps:
      - uses: Swatinem/rust-cache@v2
  t:
    runs-on: &ubuntu-runner
    - self-hosted
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'dotdot-segment-cargo-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: /root/a/../.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'alias-cargo-home-is-unverified-so-not-private' fail <<'YML'
on: [push]
x: &shared /srv/cargo
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: *shared
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'block-scalar-env-content-is-not-env-keys' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      NOTE: |
        CARGO_HOME: /srv/cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'tagged-block-scalar-body-is-not-env-keys' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      NOTE: !!str |
        CARGO_HOME: /srv/cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'run-block-body-with-indent-is-not-a-key' pass <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: |
          uses: Swatinem/rust-cache@v2
YML
    case_scan 'one-space-bare-dash-does-not-use-a-fixed-env-column' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
     -
      uses: Swatinem/rust-cache@v2
      with:
       env:
         CARGO_HOME: /srv/cargo
YML
    case_scan 'leading-dotdot-cargo-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: /../root/.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'nested-leading-dotdot-cargo-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: /a/../../root/.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'folded-block-scalar-uses-on-self-hosted-is-refused' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: >-
          Swatinem/rust-cache@v2
YML
    case_scan 'multiline-plain-uses-on-self-hosted-is-refused' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses:
          Swatinem/rust-cache@v2
YML
    case_scan 'alias-uses-on-self-hosted-is-refused' fail <<'YML'
on: [push]
x: &a Swatinem/rust-cache@v2
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: *a
YML
    case_scan 'bare-bang-tag-block-scalar-body-is-not-env-keys' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      NOTE: ! |
        CARGO_HOME: /srv/cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'bare-bang-tagged-job-is-scanned' fail <<'YML'
on: [push]
jobs:
  clean:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
  t: !
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'multiline-quoted-env-body-is-not-env-keys' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      NOTE: "x
        CARGO_HOME: /srv/cargo"
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'mixed-case-self-hosted-label-is-self-hosted' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [Self-Hosted, ubuntu-24.04]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'multiline-flow-runs-on-is-self-hosted' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [ubuntu-latest,
      self-hosted]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'anchored-key-before-uses-is-scanned' fail <<'YML'
on: [push]
jobs:
  clean:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - &x uses: Swatinem/rust-cache@v2
YML
    case_scan 'escaped-quote-multiline-scalar-body-is-not-env-keys' fail <<'YML'
on: [push]
jobs:
  clean:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
  t:
    runs-on: [self-hosted, clean-room]
    env:
      NOTE: "a \" b
        CARGO_HOME: /srv/cargo"
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'flow-step-uses-is-scanned' fail <<'YML'
on: [push]
jobs:
  clean:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - { uses: Swatinem/rust-cache@v2 }
YML
    case_scan 'flow-steps-list-uses-is-scanned' fail <<'YML'
on: [push]
jobs:
  clean:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
  t:
    runs-on: [self-hosted, clean-room]
    steps: [{ uses: Swatinem/rust-cache@v2 }]
YML
    case_scan 'flow-runs-on-continuation-at-key-column-is-self-hosted' fail <<'YML'
on: [push]
jobs:
  clean:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
  t:
    runs-on: [ubuntu-latest,
    self-hosted]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'mixed-hosted-and-custom-label-list-is-self-hosted' fail <<'YML'
on: [push]
jobs:
  clean:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
  t:
    runs-on:
      - &u ubuntu-24.04
      - &s custom-runner
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'plain-scalar-cargo-home-without-space-is-not-a-key' fail <<'YML'
on: [push]
jobs:
  clean:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
  t:
    runs-on: [self-hosted, clean-room]
    env:
      NOTE: plain
        CARGO_HOME:/srv/cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'hosted-cache-beside-a-clean-self-hosted-job' pass <<'YML'
on: [push]
jobs:
  hosted:
    runs-on: ubuntu-latest
    steps:
      - uses: Swatinem/rust-cache@v2
  fleet:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
YML
    case_scan 'cargo-home-only-in-a-comment' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    # CARGO_HOME: /srv/private  <- a comment, not a declaration
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'workflow-level-private-env' pass <<'YML'
on: [push]
env:
  CARGO_HOME: ${{ github.workspace }}/../cargo-home
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'private-cargo-home-on-a-different-step' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo build
        env:
          CARGO_HOME: /srv/other
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'private-cargo-home-on-the-cache-step' pass <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
        env:
          CARGO_HOME: /srv/job-private
YML
    case_scan 'runs-on-as-a-block-list' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on:
      - self-hosted
      - clean-room
    steps:
      - uses: actions-rust-lang/setup-rust-toolchain@v1
YML
    case_scan 'shared-cargo-home-spelled-out' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: /home/noah/.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'quoted-cache-action' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: "Swatinem/rust-cache@v2"
YML
    case_scan 'lowercase-cache-action' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: swatinem/rust-cache@v2
YML
    case_scan 'four-space-indented-job' fail <<'YML'
on: [push]
jobs:
    t:
        runs-on: [self-hosted, clean-room]
        steps:
            - uses: Swatinem/rust-cache@v2
YML
    case_scan 'root-cargo-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: /root/.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'expr-env-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: ${{ env.HOME }}/.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'step-env-does-not-leak-into-with' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
        env:
          RUST_LOG: info
        with:
          CARGO_HOME: /srv/not-an-env
YML
    case_scan 'dash-env-does-not-leak-into-with' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - env:
          RUST_LOG: info
        uses: Swatinem/rust-cache@v2
        with:
          CARGO_HOME: /srv/not-an-env
YML
    case_scan 'nested-env-under-with-does-not-exonerate' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
        with:
          env:
            CARGO_HOME: /srv/not-an-env
YML
    case_scan 'indentless-steps-list-is-scanned' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
    - uses: Swatinem/rust-cache@v2
YML
    case_scan 'quoted-job-id-is-scanned' fail <<'YML'
on: [push]
jobs:
  "t":
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
  u:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: true
YML
    case_scan 'crlf-workflow-is-scanned' fail < <(sed 's/$/\r/' <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
)
    case_scan 'quoted-uses-key-is-scanned' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - "uses": Swatinem/rust-cache@v2
YML
    case_scan 'anchored-uses-value-is-scanned' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: &c Swatinem/rust-cache@v2
YML
    case_scan 'anchored-job-id-is-scanned' fail <<'YML'
on: [push]
jobs:
  t: &t
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'job-after-anchored-job-is-scanned' fail <<'YML'
on: [push]
jobs:
  a: &a
    runs-on: ubuntu-latest
    steps:
      - run: true
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'expr-env-bracket-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: ${{ env['HOME'] }}/.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'expr-env-dquote-bracket-home-is-shared' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: ${{ env["HOME"] }}/.cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'multi-space-dash-env-does-not-leak-into-with' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      -   env:
            RUST_LOG: info
          uses: Swatinem/rust-cache@v2
          with:
            CARGO_HOME: /srv/not-an-env
YML
    case_scan 'multi-space-dash-uses-with-sibling-env-is-exonerated' pass <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      -   uses: Swatinem/rust-cache@v2
          env:
            CARGO_HOME: /srv/job-private
YML
    case_scan 'indentless-dash-env-under-with-does-not-exonerate' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: Swatinem/rust-cache@v2
        with:
        - env:
            CARGO_HOME: /srv/not-an-env
YML
    case_scan 'quoted-scalar-with-hash-does-not-hide-uses' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - name: "Step #1"
        uses: Swatinem/rust-cache@v2
YML
    case_scan 'quoted-env-with-hash-keeps-cargo-home-exoneration' pass <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      DESC: "Build #1"
      CARGO_HOME: /srv/cargo
      OTHER: "ok"
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'single-quoted-escaped-hash-keeps-cargo-home-exoneration' pass <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      DESC1: 'It''s #1' # comment with 'unclosed quote
      DESC2: "Quote \" #2" # comment with "unclosed quote
      CARGO_HOME: /srv/cargo
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'multiline-flow-step-mapping-is-scanned' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - { name: cache,
          uses: Swatinem/rust-cache@v2 }
YML
    case_scan 'multiline-flow-steps-sequence-is-scanned' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps: [
      { name: cache,
        uses: Swatinem/rust-cache@v2 }
    ]
YML
    case_scan 'anchored-bare-dash-step-does-not-match-nested-with-env' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
     - &s
      uses: Swatinem/rust-cache@v2
      with:
       env:
         CARGO_HOME: /srv/cargo
YML
    case_scan 'anchored-bare-dash-step-keeps-real-sibling-env' pass <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - &s
          uses: Swatinem/rust-cache@v2
          env:
            CARGO_HOME: /srv/cargo
YML
    case_scan 'tagged-bare-dash-step-does-not-match-nested-with-env' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
     - !!map
      uses: Swatinem/rust-cache@v2
      with:
       env:
         CARGO_HOME: /srv/cargo
YML
    case_scan 'multiline-flow-runs-on-brackets-on-own-lines-is-hosted' pass <<'YML'
on: [push]
jobs:
  hosted_build:
    runs-on: [
      ubuntu-latest
    ]
    steps:
      - uses: Swatinem/rust-cache@v2
  fleet:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
YML
    case_scan 'multiline-flow-runs-on-starting-on-next-line-is-self-hosted' fail <<'YML'
on: [push]
jobs:
  clean:
    runs-on: [self-hosted, clean-room]
    steps:
      - run: cargo test
  t:
    runs-on:
      [ubuntu-latest,
    self-hosted]
    steps:
      - uses: Swatinem/rust-cache@v2
YML
    case_scan 'flow-step-space-before-colon-uses-is-scanned' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps: [{ uses : Swatinem/rust-cache@v2 }]
YML
    case_scan 'flow-step-anchored-uses-key-is-scanned' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps: [{ &u uses: Swatinem/rust-cache@v2 }]
YML
    case_scan 'flow-step-tagged-uses-key-is-scanned' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps: [{ !!str uses: Swatinem/rust-cache@v2 }]
YML
    case_scan 'block-step-space-before-colon-uses-is-scanned' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses : Swatinem/rust-cache@v2
YML
    case_scan 'run-and-env-json-with-uses-brace-is-not-a-cache-use' pass <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      JSON: '{"uses": ""}'
    steps:
      - run: echo '{uses: ""}'
YML
    # actions/cache RESTORES into the literal path it names, whatever
    # CARGO_HOME the job set.
    case_scan 'cache-of-home-cargo-beside-a-private-cargo-home' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: /srv/cargo
    steps:
      - uses: actions/cache@v6
        with:
          path: |
            target
            ~/.cargo/registry
          key: k
YML
    case_scan 'cache-restore-of-dollar-home-cargo' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: actions/cache/restore@v6
        with:
          path: $HOME/.cargo/git
          key: k
YML
    case_scan 'cache-save-of-a-named-home-cargo-with-first' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - with:
          key: k
          path:
            /home/*/.cargo
        uses: "actions/cache/save@v6"
YML
    case_scan 'flow-step-cache-of-home-cargo' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - { uses: actions/cache@v6, with: { path: ~/.cargo/registry, key: k } }
YML
    case_scan 'cache-of-cargo-home-that-is-not-private' fail <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: actions/cache@v6
        with:
          path: ${{ env.CARGO_HOME }}/registry
          key: k
YML
    case_scan 'cache-of-the-private-cargo-home' pass <<'YML'
on: [push]
jobs:
  t:
    runs-on: [self-hosted, clean-room]
    env:
      CARGO_HOME: ${{ github.workspace }}-cargo-home
    steps:
      - uses: actions/cache@v6
        with:
          path: |
            ${{ env.CARGO_HOME }}/registry
            !~/.cargo/registry/src
          key: k
YML
    case_scan 'home-cargo-path-outside-a-self-hosted-cache-step' pass <<'YML'
on: [push]
jobs:
  hosted:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/cache@v6
        with:
          path: ~/.cargo/registry
          key: k
  fleet:
    runs-on: [self-hosted, clean-room]
    steps:
      - uses: actions/upload-artifact@v4
        with:
          path: ~/.cargo/registry
      - uses: actions/cache@v6
        with:
          path: target
          key: ~/.cargo/k
      - run: ls ~/.cargo
YML
    mkdir -p "$tmp/unreadable/.github/workflows"
    cp "$tmp/good/.github/workflows/ci.yml" "$tmp/unreadable/.github/workflows/good.yml"
    cp "$tmp/good/.github/workflows/ci.yml" "$tmp/unreadable/.github/workflows/locked.yml"
    # A dangling link, not chmod 000: root reads a mode-000 file, so a chmod case
    # passes or fails by who runs it. Require the named unreadable refusal.
    rm -f "${tmp:?}/unreadable/.github/workflows/locked.yml"
    ln -s "${tmp:?}/unreadable/no-such-target.yml" "${tmp:?}/unreadable/.github/workflows/locked.yml"
    local ur urc=0
    ur=$(scan "$tmp/unreadable" 2>&1) || urc=$?
    if [ "$urc" -eq 0 ]; then
        printf '  FAIL unreadable workflow file was silently skipped\n'; rc=1
    else
        case "$ur" in *'is unreadable'*) printf '  ok   unreadable-workflow-fails-closed -> fail\n' ;;
            *) printf '  FAIL unreadable workflow not named as unreadable\n'; rc=1 ;; esac
    fi

    if [ "$rc" -ne 0 ]; then
        printf 'lint-rust-cache-guard --selftest: NO-GO — the instrument is broken\n' >&2
        return 1
    fi
    printf 'lint-rust-cache-guard --selftest: OK (%d cases)\n' "$ncase"
    return 0
}

case "${1:-}" in
    --selftest) selftest; exit $? ;;
    -h|--help) usage; exit 0 ;;
    "") scan "."; exit $? ;;
    *) printf 'unknown argument: %s\n' "$1" >&2; usage >&2; exit 2 ;;
esac
