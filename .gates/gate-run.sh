#!/bin/sh
# gate-run.sh GATE_ID FACTS: GATE-FLOW-001 MP2. Prints one GATE line (spec 5.1)
# for one gate run, from the wrapper's observations (FACTS) and the base
# commit's manifest. Read-only, network-free. Wired nowhere: nothing calls it.
#
# FACTS holds key=value lines written by the wrapper. No log text is read
# (5.2). Relative paths in FACTS resolve against FACTS' own directory.
#   manifest=PATH       base commit's .gates/gates.yaml
#   changed=PATH        changed paths, one per line
#   probe=ok|fail       setup probes (5.2 rule 3)
#   phase=setup|run     last phase the wrapper reached (GATE-PHASE)
#   exit=N              gate command exit status
#   timed_out=0|1       wrapper's own timer fired (rule 5)
#   interrupted=0|1     TERM, HUP or INT reached the wrapper, or seat flag (rule 6)
#   post_probe=ok|fail  setup probes after the run (rule 7)
#   signaled=0|1        command died of a signal the wrapper did not send (rule 8)
#   secs, budget_s, seat, sha, base, try: copied into the line
#
# Readings where the spec is silent (narrowest that fits):
#  - Manifest: `inert:` is one header line of space-separated globs; each
#    `- id:` record has `paths:` and `full_on:` as space-separated globs.
#    Globs are shell case patterns. A leading `**/` also matches zero dirs.
#  - Precedence (3.1 PC1): matched by any gate beats inert, so a path a gate
#    selects always runs that gate.
#  - PC4 "matched by other gates only": this gate matches no changed path and
#    no path is unmatched. A Makefile in build's full_on therefore makes a
#    Makefile-only diff na for fmt-check, and never na for build.
#  - Any unmatched path (PC2) makes na illegal for every gate, not only build,
#    test and lint. Those three then run the whole workspace.
#  - Empty changed list: UNMEASURED setup (there is no diff to classify).
#  - Refused manifest (PC3), or a gate id missing from it: UNMEASURED setup.
#  - Run phase order: interruption (6), timeout (5), exit 0 (4), seat break
#    after non-zero exit (7), signal (8), else defect (9). Rule 7 fires only on
#    post_probe=fail: an absent probe is not an observed break.
#  - Run phase with no exit fact: UNMEASURED runner (the wrapper did not see it).
#  - A phase other than run after the probes passed: UNMEASURED setup.

set -u -f

SECS=0 BUDGET=0 SEAT='?' SHA='?' BASE='?' TRY='?' PATHS='?/?/?'

emit() { # emit STATE CLASS DETAIL: print the GATE line and stop
  printf 'GATE %s %s %s %ss/%ss seat=%s sha=%s base=%s try=%s paths=%s -- %s\n' \
    "$GID" "$1" "$2" "$SECS" "$BUDGET" "$SEAT" "$SHA" "$BASE" "$TRY" "$PATHS" "$3"
  exit 0
}

fact() { # fact KEY DEFAULT: last value of KEY in FACTS
  _v=$(sed -n "s/^$1=//p" "$FACTS" 2>/dev/null | tail -n 1)
  printf '%s\n' "${_v:-$2}"
}

resolve() { # resolve PATH: relative to FACTS' directory
  case $1 in
    /* | '') printf '%s\n' "$1" ;;
    *) printf '%s/%s\n' "$DIR" "$1" ;;
  esac
}

matches() { # matches PATH PATTERNS: 0 if any pattern matches PATH
  for _pat in $2; do
    case $_pat in
      '**/'*)
        _rest=${_pat#'**/'}
        # shellcheck disable=SC2254 # intentional glob match
        case $1 in
          $_rest | */$_rest) return 0 ;;
        esac ;;
      *)
        # shellcheck disable=SC2254 # intentional glob match
        case $1 in
          $_pat) return 0 ;;
        esac ;;
    esac
  done
  return 1
}

[ $# -eq 2 ] || { echo "usage: gate-run.sh GATE_ID FACTS" >&2; exit 2; }
GID=$1
FACTS=$2
[ -r "$FACTS" ] || emit UNMEASURED setup "facts unreadable (rule 1)"
DIR=$(dirname "$FACTS")
SECS=$(fact secs 0)
BUDGET=$(fact budget_s 0)
SEAT=$(fact seat '?')
SHA=$(fact sha '?')
BASE=$(fact base '?')
TRY=$(fact try '?')

MAN=$(resolve "$(fact manifest '')")
CHG=$(resolve "$(fact changed '')")
if [ ! -r "$MAN" ] || [ ! -r "$CHG" ]; then
  emit UNMEASURED setup "base manifest or changed list unreadable (rule 1)"; fi

# Manifest -> TBL lines: "inert||globs" and "gate|id|globs".
SEP="|"
TBL=$(mktemp) || exit 2
trap 'rm -f "${TBL:?}"' EXIT
awk '
  function flush() { if (id != "") printf "gate|%s|%s\n", id, pats; id = "" }
  /^- id:/ { flush(); id = $3; pats = ""; next }
  /^[ \t]*inert:/ { sub(/^[ \t]*inert:/, ""); printf "inert||%s\n", $0; next }
  /^[ \t]*(paths|full_on):/ { sub(/^[ \t]*[a-z_]+:/, ""); pats = pats " " $0 }
  END { flush() }' "$MAN" >"$TBL"

INERT='' GPATS='' APATS='' FOUND=0
while IFS="$SEP" read -r kind id pats; do
  case $kind in
    inert) INERT=$pats ;;
    gate)
      APATS="$APATS $pats"
      if [ "$id" = "$GID" ]; then FOUND=1; GPATS=$pats; fi ;;
  esac
done <"$TBL"

# PC3: inert may hold only the fixed list, and no probe path may match it.
PROBES="Makefile Cargo.toml Cargo.lock .cargo/config.toml rust-toolchain.toml x.rs x.sh .github/workflows/x.yml .gates/x"
REFUSED=
for pat in $INERT; do
  case $pat in
    '**/*.md' | 'docs/**' | 'LICENSE*' | '.gitignore') ;;
    *) REFUSED="not in fixed list: $pat" ;;
  esac
  for probe in $PROBES; do
    # shellcheck disable=SC2254 # intentional glob match
    case $probe in
      $pat) REFUSED="matches probe $probe: $pat" ;;
    esac
  done
done
[ -z "$REFUSED" ] || emit UNMEASURED setup "base manifest refused (PC3): $REFUSED"
[ "$FOUND" -eq 1 ] || emit UNMEASURED setup "gate $GID not in base manifest (rule 1)"

# PC1/PC5: classify every changed path from the base manifest.
m=0 i=0 u=0 gm=0
while IFS= read -r p; do
  [ -n "$p" ] || continue
  if matches "$p" "$APATS"; then
    m=$((m + 1))
    if matches "$p" "$GPATS"; then gm=$((gm + 1)); fi
  elif matches "$p" "$INERT"; then
    i=$((i + 1))
  else
    u=$((u + 1))
  fi
done <"$CHG"
PATHS="$m/$i/$u"
[ $((m + i + u)) -gt 0 ] || emit UNMEASURED setup "empty changed list (rule 1)"

# Rule 2 (PC4): na only when every path is inert or matched by other gates.
if [ "$u" -eq 0 ] && [ "$gm" -eq 0 ]; then
  if [ "$m" -eq 0 ]; then emit PASS na "success: inert paths only ($i files)"; fi
  emit PASS na "matched by other gates only ($m files)"
fi

# Rule 3: a probe that fails, or is not observed, before the command starts.
[ "$(fact probe none)" = ok ] || emit UNMEASURED setup "setup probe failed or not observed (rule 3)"
[ "$(fact phase none)" = run ] || emit UNMEASURED setup "wrapper stopped in setup, no run phase (rule 3)"

# Run phase, rules 4 to 9, in the order of their rows.
if [ "$(fact interrupted 0)" = 1 ]; then
  emit UNMEASURED runner "wrapper got TERM, HUP or INT, or seat flag set (rule 6)"
fi
if [ "$(fact timed_out 0)" = 1 ]; then
  emit UNMEASURED timeout "wrapper timer killed the command at ${BUDGET}s (rule 5)"
fi
EXIT=$(fact exit '')
[ -n "$EXIT" ] || emit UNMEASURED runner "no exit status observed (rule 6 scope)"
if [ "$EXIT" = 0 ]; then emit PASS ok "exit 0 within budget (rule 4)"; fi
if [ "$(fact post_probe ok)" = fail ]; then
  emit UNMEASURED runner "seat probe broke after non-zero exit (rule 7)"
fi
if [ "$(fact signaled 0)" = 1 ]; then
  emit FAIL signal "died of a signal the wrapper did not send (rule 8)"
fi
emit FAIL defect "exit $EXIT, no seat break observed (rule 9)"
