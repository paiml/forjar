#!/usr/bin/env bash
# Re-run the defect ledger's own repros and fail when one still reproduces.
#
# WHY THIS EXISTS. docs/cli-defects.json holds 85 defects under `confirmed`,
# every one investigated, reproduced and written down against forjar 1.12.3.
# A 1.16.0 audit re-ran them: FOURTEEN still reproduced. They survived 1.13,
# 1.14, 1.15 and 1.16 — not because they were hard, but because nothing ever
# re-ran the ledger. A defect register written once and never replayed is not a
# register; it is a list of things you have decided to tolerate, whether or not
# you decided that. (GH #299, #300.)
#
# WHY IT IS OPT-IN, AND WHY THAT IS NOT A LOOPHOLE. The `repro` field is human
# prose — "write 3-file config (params.sandbox=$D)" — not a script. A harness
# that tried to execute `repro` would run nothing and report success, which is
# precisely the vacuous-pass shape this whole corpus is about. So replay runs
# only entries carrying an explicit `replay` script, AND it reports the
# denominator on every run, AND it refuses to succeed when nothing ran. The
# number of unreplayable entries is visible in every log line rather than
# implied by silence.
#
# EXIT CODES
#   0  every replayable entry is fixed (and at least one ran)
#   1  an entry still reproduces, or nothing was replayable, or the instrument
#      itself could not run
set -uo pipefail

emit_ledger_rows() {
    local ledger="$1"
    jq -er '
      (if type != "object" then error("ledger must be an object") else . end) |
      (if has("confirmed") then .confirmed else [] end) |
      (if type != "array" then error("confirmed must be an array") else . end) | .[] |
      (if type != "object" then error("confirmed entry must be an object") else . end) |
      ((.id // "?") | tostring) as $id |
      ((.severity // "?") | tostring) as $sev |
      (if ($id == "" or $sev == "" or ($id | test("[\t\r\n]")) or ($sev | test("[\t\r\n]"))) then error("invalid id or severity") else . end) |
      ((.replay | type == "string") and ((.replay | gsub("^[[:space:]]+|[[:space:]]+$"; "")) | length > 0)) as $has |
      (if $has then (.replay | sub("(\r\n|\n|\r)\\z"; "") | gsub("\r\n|\r|\n"; " ")) else "" end) as $script |
      "\($id)\t\($sev)\t\(if $has then "yes" else "no" end)\t\($script)"
    ' -- "$ledger"
}

run_self_test() {
    local self="${BASH_SOURCE[0]}"
    (
        td="$(mktemp -d)" || exit 1
        trap 'rm -rf "${td:?}"' EXIT
        trap 'exit 130' INT
        trap 'exit 143' TERM
        cat >"$td/fake-forjar" <<'STUB'
#!/bin/sh
echo "forjar 0.0.0-selftest"
STUB
        chmod +x "$td/fake-forjar"

        for name in bad empty null-confirmed null-entry bad-id fail; do
            case "$name" in
                bad)            printf '{bad json' >"$td/$name.json" ;;
                empty)          printf '{"confirmed":[]}\n' >"$td/$name.json" ;;
                null-confirmed) printf '{"confirmed":null}\n' >"$td/$name.json" ;;
                null-entry)     printf '{"confirmed":[null]}\n' >"$td/$name.json" ;;
                bad-id)         printf '{"confirmed":[{"id":"a\\tb","severity":"low","replay":"exit 0"}]}\n' >"$td/$name.json" ;;
                fail)           printf '{"confirmed":[{"id":"d-fail","severity":"high","replay":"exit 1"}]}\n' >"$td/$name.json" ;;
            esac
            if ONLY="" FORJAR="$td/fake-forjar" LEDGER="$td/$name.json" bash "$self" >/dev/null 2>&1; then
                echo "SELF-TEST FAIL: $name fixture should fail" >&2
                exit 1
            fi
        done

        cat >"$td/ok.json" <<'JSON'
{"confirmed":[{"id":"d-ok","severity":"low","replay":"v=$(printf '%s' 'a\\b');\r\n\r\n[ \"$v\" = 'a\\b' ];\r\nexit 0\r\n"}]}
JSON
        got_row="$(emit_ledger_rows "$td/ok.json")" || exit 1
        want_row="$(printf 'd-ok\tlow\tyes\t%s' 'v=$(printf '\''%s'\'' '\''a\b'\'');  [ "$v" = '\''a\b'\'' ]; exit 0')"
        if [ "$got_row" != "$want_row" ]; then
            echo "SELF-TEST FAIL: CRLF/blank-line row mismatch" >&2
            exit 1
        fi
        if ! ONLY="" FORJAR="$td/fake-forjar" LEDGER="$td/ok.json" bash "$self" >/dev/null 2>&1; then
            echo "SELF-TEST FAIL: fixed CRLF/blank-line backslash replay should pass" >&2
            exit 1
        fi
        echo "ledger-replay.sh --self-test: PASS (8/8)"
    )
}

if [ "${1:-}" = "--self-test" ]; then
    command -v jq >/dev/null 2>&1 || { echo "FAIL: jq is required"; exit 1; }
    run_self_test
    exit $?
fi

LEDGER="${LEDGER:-docs/cli-defects.json}"
FORJAR="${FORJAR:-$(command -v forjar || true)}"
ONLY="${ONLY:-}"    # optional: replay a single id

command -v jq >/dev/null 2>&1 || { echo "FAIL: jq is required to read $LEDGER"; exit 1; }
[ -f "$LEDGER" ] || { echo "FAIL: no ledger at $LEDGER — unmeasured is not passing"; exit 1; }
[ -n "$FORJAR" ] && [ -x "$FORJAR" ] || {
    echo "FAIL: no forjar binary (set \$FORJAR). An absent subject is a NO-GO, not a skip."
    exit 1
}

echo "ledger-replay against $("$FORJAR" --version)"
echo "ledger: $LEDGER"
echo

WORK="$(mktemp -d)" || exit 1
trap 'rm -rf "${WORK:?}"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Hand each replay script a clean sandbox and the binary under test. Scripts
# MUST confine themselves to $SANDBOX: the ledger's own rules are file/command
# resources under /tmp, machine addr 127.0.0.1, never a real host or state dir.
run_one() {
    local id="$1" script="$2"
    local sandbox="$WORK/$id"
    mkdir -p "$sandbox"
    (
        cd "$sandbox" || exit 90
        export FORJAR SANDBOX="$sandbox"
        # shellcheck disable=SC2086
        timeout 120 sh -c "$script"
    ) >"$WORK/$id.out" 2>&1
    return $?
}

total=0; replayable=0; fixed=0; still=0; errored=0
declare -a STILL_LIST=() ERR_LIST=()

emit_ledger_rows "$LEDGER" >"$WORK/rows.tsv" || {
    echo "FAIL: could not parse ledger $LEDGER — unmeasured is not passing"
    exit 1
}

while IFS=$'\t' read -r id sev has script; do
    total=$((total+1))
    [ -n "$ONLY" ] && [ "$ONLY" != "$id" ] && continue
    [ "$has" = "yes" ] || continue
    replayable=$((replayable+1))

    run_one "$id" "$script"; rc=$?
    case "$rc" in
        # A replay script asserts THE DEFECT IS GONE. It exits 0 when the
        # behaviour is correct now, and non-zero when the old defect still
        # reproduces — so the script reads as a test, not as a re-enactment.
        0)   fixed=$((fixed+1));  printf '  fixed  %-58s %s\n' "$id" "$sev" ;;
        124) errored=$((errored+1)); ERR_LIST+=("$id (timed out after 120s)")
             printf '  ERROR  %-58s timeout\n' "$id" ;;
        90)  errored=$((errored+1)); ERR_LIST+=("$id (sandbox unusable)")
             printf '  ERROR  %-58s sandbox\n' "$id" ;;
        *)   still=$((still+1)); STILL_LIST+=("$id")
             printf '  STILL  %-58s %s (rc=%s)\n' "$id" "$sev" "$rc" ;;
    esac
done < "$WORK/rows.tsv"

echo
echo "replayed $replayable of $total confirmed entries: $fixed fixed, $still still reproducing, $errored errored"
echo "$((total - replayable)) entr(ies) carry no \`replay\` script and were NOT tested"

rc=0

# NOTHING RAN IS A FAILURE. A sweep that replayed zero entries and reported
# success is the defect this harness exists to catch, one level up.
if [ "$replayable" -eq 0 ]; then
    echo
    echo "FAIL: no entry carried a \`replay\` script, so this run measured NOTHING."
    echo "  Add \`\"replay\": \"<sh that exits 0 iff the defect is gone>\"\` to ledger entries."
    rc=1
fi

if [ "$still" -gt 0 ]; then
    echo
    echo "FAIL: $still ledger defect(s) still reproduce:"
    for i in "${STILL_LIST[@]}"; do
        echo "  - $i"
        # PMAT-240: head FIRST. `sed file | head -12` leaves sed writing into a
        # pipe head has closed; this way head reads the file and sed consumes
        # everything head produced, so nothing exits early on a full pipe.
        head -12 "$WORK/$i.out" | sed 's/^/      /'
    done
    rc=1
fi

if [ "$errored" -gt 0 ]; then
    echo
    echo "FAIL: $errored replay script(s) could not run. Unmeasured is not passing:"
    for i in "${ERR_LIST[@]}"; do echo "  - $i"; done
    rc=1
fi

[ "$rc" -eq 0 ] && echo && echo "every replayable ledger defect is fixed"
exit "$rc"
