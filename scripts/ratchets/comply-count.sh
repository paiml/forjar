#!/usr/bin/env bash
# Count the findings ONE comply check reports, for the `.pmat-ratchet.toml`
# entry that ratchets it (PMAT-243).
#
# Usage: scripts/ratchets/comply-count.sh CB-2110
#
# Prints one integer on stdout and nothing else, because that is what
# `pmat comply ratchet` reads. Every unmeasurable outcome exits non-zero rather
# than printing a zero: the ratchet's own documentation says a measurement of 0
# against a non-zero baseline has two explanations — the largest improvement in
# the project's history, or a predicate that has rotted — and nothing in the
# number can tell them apart. A rotted check id would print 0 and read as
# perfection, so an id the roster does not carry is a FAILED measurement.
set -euo pipefail
# ASCII digits only: under a UTF-8 locale [0-9] matches fullwidth digits.
export LC_ALL=C

cd "$(dirname "${BASH_SOURCE[0]}")/../.."

# ------------------------------------------------------------ RECURSION GUARD
#
# THIS SCRIPT MUST NEVER RUN INSIDE ITSELF (forjar#522).
#
# `pmat comply check` evaluates `.pmat-ratchet.toml` (CB-2102) and RUNS every
# measurement command it declares. A ratchet entry whose command is this script
# is therefore a cycle by construction, and neither side had a guard. Measured
# on Lambda-Vector, 2026-09-11, pmat 3.40.0, 48 cores, from an idle box:
#
#   total processes        9,740
#   comply-count.sh        5,781
#   pmat comply check      1,462
#   load average (1 min)   379, peaking at 3,026
#   CPU pressure some/10s  83%
#
# The `.pmat-ratchet.toml` that caused it was never committed and is not on
# disk, so the cycle cannot occur in this repository today. That is not a
# safeguard — it is the absence of one input — and the next person to declare a
# ratchet metric would rediscover it on a shared machine. Two things stop it
# here: a sentinel that refuses the re-entry outright, and a process cap so a
# cycle nobody anticipated dies in the hundreds rather than the thousands.
#
# The refusal exits NON-ZERO and prints nothing on stdout. A 0 would read as
# "this check reports no findings", which is the largest improvement in the
# project's history spelled identically to a script eating the machine.
if [ -n "${COMPLY_COUNT_ACTIVE:-}" ]; then
  echo "comply-count: refusing to run inside itself — pmat comply check re-entered the ratchet (forjar#522)" >&2
  exit 3
fi
export COMPLY_COUNT_ACTIVE=1

# A cycle this guard does not anticipate still dies small.
#
# `ulimit -u` is RLIMIT_NPROC, which on Linux is PER USER and counts THREADS,
# not processes. Both halves of that were learned the hard way here:
#
#   a fixed `ulimit -u 256`        killed this script's own fork at once —
#                                  the account was already running 226
#                                  PROCESSES, and 2,352 THREADS
#   `processes + 64`               did too, for the same reason: the limit is
#                                  compared against the thread count
#   measured, this account          2,352 threads at rest, 2,486 at the peak of
#                                  one `pmat comply check` — so a comply run
#                                  costs about 134 threads
#
# A cap that fails on a busy machine is the gate going red for the wrong
# reason, which is the defect this whole file exists to avoid. So the cap is
# RELATIVE and measured in the unit the kernel actually compares: threads now,
# plus room for several comply runs and no more. A cycle then dies within its
# first level or two instead of at 9,740 processes.
#
# AND IT FAILS CLOSED. An unreadable thread count or a refused `ulimit` used to
# print a warning and run the measurement anyway. Three review lanes refuted
# that, and they are right: a warning on stderr, in a gate whose caller captures
# stdout, is indistinguishable from no cap at all — and this repository has now
# measured what no cap costs. An unbounded run is an UNGUARDED run, and a red
# gate is the cheaper of the two failures by a factor of 9,740.
threads="$(ps -u "$(id -un)" -L --no-headers 2>/dev/null | wc -l)" || threads=""
case "$threads" in
  ''|0|*[!0-9]*)
    echo "comply-count: cannot read this account's thread count (ps), so a runaway cycle could not be bounded — refusing to measure rather than run unguarded (forjar#522)" >&2
    exit 4
    ;;
esac
if ! ulimit -u $((threads + 512)) 2>/dev/null; then
  echo "comply-count: ulimit -u refused at $((threads + 512)), so a runaway cycle could not be bounded — refusing to measure rather than run unguarded (forjar#522)" >&2
  exit 4
fi

want="${1:?usage: comply-count.sh CB-NNNN}"

tmp="$(mktemp "${TMPDIR:-/tmp}/comply-count.XXXXXX")"
trap 'rm -f -- "${tmp:?}"' EXIT
rc=0
pmat comply check --format json >"$tmp" 2>/dev/null || rc=$?
if [ ! -s "$tmp" ]; then
  echo "comply-count: pmat comply check produced no output (exit ${rc})" >&2
  exit 2
fi
# Command substitution drops NUL bytes, so refuse one before the file is read.
if [ "$(wc -c <"$tmp")" -ne "$(tr -d '\000' <"$tmp" | wc -c)" ]; then
  echo "comply-count: NUL byte in pmat output" >&2
  exit 1
fi
# Raw control bytes are refused anywhere in the output, before tokenising, so a
# byte the token pattern would drop as whitespace (vertical tab, form feed) is
# still refused. Tab, line feed and carriage return are JSON whitespace.
if LC_ALL=C grep -q $'[\x01-\x08\x0b\x0c\x0e-\x1f]' "$tmp"; then
  echo "comply-count: raw control byte in pmat output — refusing" >&2
  exit 1
fi
json="$(<"$tmp")"

# WHAT IS READ, AND WHAT IS NOT. This is a token stream, not a parser.
# Refused anywhere in the output: a raw control byte other than tab, line feed and
# carriage return (0x01-0x08, 0x0b, 0x0c, 0x0e-0x1f), a line feed inside a string,
# and a bare token that is not a JSON number, true, false or null. Tab, line feed
# and carriage return are JSON whitespace between tokens.
# Within the first check whose name is the id, name, status and message are read
# from their string values; an escaped name or status is refused, and a status
# must be pass, fail or warn. NOT checked: brackets, commas and colons are not
# validated, and escapes in a message are not validated. An id with no check
# falls through to the `no check named` exit 1.
#
# A raw line feed inside a string splits it across two lines, and grep reads one
# line at a time. Every line of valid JSON opens and closes its strings on that
# line (a line feed only sits between tokens), so an odd number of unescaped
# quotes on any line proves that a string spans lines.
while IFS= read -r line || [ -n "$line" ]; do
  line="${line//\\\\/}"
  line="${line//\\\"/}"
  quotes="${line//[^\"]/}"
  if [ $(( ${#quotes} % 2 )) -ne 0 ]; then
    echo "comply-count: raw control byte (line feed) inside a string in pmat output — refusing" >&2
    exit 1
  fi
done <<<"$json"

tokens="$(grep -oE '"([^"\\]|\\.)*"|[][{}:,]|[^][{}:,"[:space:]]+' <<<"$json" || true)"

# Whitespace is never a token, so any other control byte in the token list sits
# inside a string (a raw tab or carriage return) or inside a bare token. Refuse.
if grep -q $'[\x01-\x09\x0b-\x1f]' <<<"$tokens"; then
  echo "comply-count: raw control byte in pmat output — refusing" >&2
  exit 1
fi

# A bare token is an unquoted run that is not structure. JSON allows only a
# number, true, false or null there, so anything else is refused, wherever it is.
bare="$(grep -vE '^("|[][{}:,]$)' <<<"$tokens" | grep -vxE -e '-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?|true|false|null' | head -n 1 || true)"
if [ -n "$bare" ]; then
  echo "comply-count: bare word in pmat output, not a JSON string, number, true, false or null: ${bare:0:40}" >&2
  exit 1
fi
stk_kind=()
stk_label=()
prev2=""
prev1=""

# True inside a check: the top-level object, then "checks", then the check.
in_check() {
  [ "${#stk_kind[@]}" -eq 3 ] &&
    [ "${stk_kind[0]}" = "{" ] && [ "${stk_kind[1]}" = "[" ] &&
    [ "${stk_label[1]}" = "checks" ] && [ "${stk_kind[2]}" = "{" ]
}

while IFS= read -r tok; do
  case "$tok" in
    "{" | "[")
      if [ "$tok" = "{" ] && [ "${#stk_kind[@]}" -eq 2 ]; then
        name=""
        status=""
        msg=""
      fi
      label=""
      if [ "$prev1" = ":" ] && [ "${prev2:0:1}" = '"' ]; then
        label="${prev2#?}"
        label="${label%?}"
      fi
      stk_kind+=("$tok")
      stk_label+=("$label")
      ;;
    "}" | "]")
      if [ "$tok" = "}" ] && in_check; then
        # The first check named "<id>:" decides; a status is pass, fail or warn.
        # A count is the leading integer, at most 15 digits, leading zeros dropped.
        if [[ "$name" == "${want}:"* ]]; then
          case "${status,,}" in
            pass) echo 0; exit 0 ;;
            fail | warn) ;;
            *) echo "comply-count: ${want} has unsupported status '${status}'" >&2; exit 1 ;;
          esac
          if [[ "$msg" =~ ^[[:space:]]*([0-9]+)[[:space:]]+finding ]]; then
            digits="${BASH_REMATCH[1]}"
            if [ "${#digits}" -gt 15 ]; then
              echo "comply-count: ${want} reports a finding count too long to read: ${msg:0:40}" >&2
              exit 1
            fi
            digits="${digits#"${digits%%[!0]*}"}"
            echo "${digits:-0}"
            exit 0
          fi
          echo "comply-count: ${want} reports ${status} but its message carries no finding count: ${msg:0:120}" >&2
          exit 1
        fi
      fi
      if [ "${#stk_kind[@]}" -gt 0 ]; then
        unset "stk_kind[${#stk_kind[@]}-1]" "stk_label[${#stk_label[@]}-1]"
      fi
      ;;
    '"'*)
      if [ "$prev1" = ":" ] && [ "${prev2:0:1}" = '"' ] && in_check; then
        key="${prev2#?}"
        key="${key%?}"
        val="${tok#?}"
        val="${val%?}"
        if [[ "$prev2" == *\\* ]] || { [[ "$key" =~ ^(name|status)$ ]] && [[ "$tok" == *\\* ]]; }; then
          echo "comply-count: unsupported escape in a name or status" >&2
          exit 1
        fi
        case "$key" in
          name) name="$val" ;;
          status) status="$val" ;;
          message) msg="$val" ;;
        esac
      fi
      ;;
  esac
  prev2="$prev1"
  prev1="$tok"
done <<<"$tokens"

echo "comply-count: no check named ${want} in the comply roster — the id has rotted, and a rotted id must not read as zero findings" >&2
exit 1
