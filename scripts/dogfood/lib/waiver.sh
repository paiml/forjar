#!/usr/bin/env bash
# Gate T's ONE waiver: the unticketed PRs of v1.34.2, and nothing else.
#
# SOURCED, NOT RUN, after lib/releases.sh, by scripts/dogfood/tagged.sh. The
# caller defines `fail()` first and has loaded DOGFOOD_RELEASES.
#
# RULING. Operator, verbatim, relayed by arbiter-cop at 2026-11-30T17:51Z:
#   Question: forjar main red, Gate T, 11 PRs in v1.34.2 name no ticket.
#   Answer: "Waive v1.34.2 only"
# The red-forjar2 quorum (two lanes) found no honest alias for these PRs and
# put the waiver to the operator as the only lever left that is not a rewrite
# of history (docs/roadmaps/releases.yaml, the pr_ticket_aliases comment).
#
# WHAT IS WAIVED, AND ONLY THIS. T3's "name no roadmap ticket" verdict for the
# window of v1.34.2, when the unticketed set measured there is EXACTLY the
# eleven PRs below. The tag and the set are pinned HERE, in the gate, not only
# in the ledger: a ledger edit cannot widen the waiver to another release or
# another PR, because any waiver the ledger declares that is not this one is
# red. A twelfth unticketed PR in v1.34.2 is red. One of the eleven that comes
# to name a ticket makes the waiver stale, which is red too: the waiver states
# a measured fact, and a fact that stopped being true is a false record.
# Strays (an id that is no row) are never waived, in v1.34.2 or anywhere.
GATE_T_WAIVER_TAG="v1.34.2"
GATE_T_WAIVER_PRS="1026 1087 1091 1094 1218 1219 1248 1250 1251 1252 1255"

# Validate the ledger's gate_t_waivers -> GATE_T_WAIVER_DECLARED (1 or 0) and
# GATE_T_WAIVER_RULING. Absent or [] declares none. Anything else must be
# exactly one entry {tag: v1.34.2, unticketed_prs: the eleven, ruling: text
# quoting "Waive v1.34.2 only"}, or the gate is red.
gate_t_waiver_load() {
  local rc=0 n tag prs ruling
  GATE_T_WAIVER_DECLARED=0
  GATE_T_WAIVER_RULING=""
  n="$(jq -r 'if has("gate_t_waivers") then (.gate_t_waivers | if type == "array" then length else "not-a-list" end) else 0 end' <<<"$DOGFOOD_RELEASES")" || rc=$?
  if [ "$rc" -ne 0 ]; then
    fail "jq exited ${rc} reading gate_t_waivers — UNMEASURED"
  fi
  case "$n" in
    0) return 0 ;;
    1) ;;
    *) fail "gate_t_waivers declares ${n} entries: the only waiver ruled is ${GATE_T_WAIVER_TAG} for PR(s) ${GATE_T_WAIVER_PRS} (operator, \"Waive v1.34.2 only\"), so the ledger may declare that one entry or none" ;;
  esac
  tag="$(jq -r '.gate_t_waivers[0].tag | if type == "string" then . else "-not-a-string-" end' <<<"$DOGFOOD_RELEASES")" || rc=$?
  prs="$(jq -r '.gate_t_waivers[0].unticketed_prs | if type == "array" and all(.[]; type == "number") then (sort | map(tostring) | join(" ")) else "-not-a-number-list-" end' <<<"$DOGFOOD_RELEASES")" || rc=$?
  ruling="$(jq -r '.gate_t_waivers[0].ruling | if type == "string" then . else "" end' <<<"$DOGFOOD_RELEASES")" || rc=$?
  if [ "$rc" -ne 0 ]; then
    fail "jq exited ${rc} reading the gate_t_waivers entry — UNMEASURED"
  fi
  if [ "$tag" != "$GATE_T_WAIVER_TAG" ]; then
    fail "gate_t_waivers names ${tag}: the only waiver ruled is ${GATE_T_WAIVER_TAG} (operator, \"Waive v1.34.2 only\"); no other release is waived"
  fi
  if [ "$prs" != "$GATE_T_WAIVER_PRS" ]; then
    fail "gate_t_waivers for ${tag} names PR(s) [${prs}]: the ruled waiver is exactly [${GATE_T_WAIVER_PRS}]; no other PR is waived"
  fi
  case "$ruling" in
    *'"Waive v1.34.2 only"'*) ;;
    *) fail "gate_t_waivers for ${tag} does not cite the ruling: its ruling: field must quote the operator's answer \"Waive v1.34.2 only\"" ;;
  esac
  n="$(jq -r --arg t "$tag" '[.releases[] | select(.tag == $t)] | length' <<<"$DOGFOOD_RELEASES")" || rc=$?
  if [ "$rc" -ne 0 ] || [ "$n" != 1 ]; then
    fail "gate_t_waivers names ${tag} and the ledger has ${n:-no} row for it (jq exit ${rc}): a waiver for a release the ledger does not declare waives nothing"
  fi
  GATE_T_WAIVER_DECLARED=1
  GATE_T_WAIVER_RULING="$ruling"
}

# T3's unticketed verdict for window $1 with unticketed set $2 ("#n #m ...").
# Exit 0 when the declared waiver covers it exactly (and say so on stdout);
# exit 1 when no waiver applies (the caller fails as before); red when the
# waiver's release is measured with any other unticketed set, the empty set
# included (a stale waiver).
gate_t_waived() {
  local tag="$1" got
  [ "${GATE_T_WAIVER_DECLARED:-0}" = 1 ] || return 1
  [ "$tag" = "$GATE_T_WAIVER_TAG" ] || return 1
  got="$(tr ' ' '\n' <<<"${2//#/}" | awk 'NF' | sort -n | tr '\n' ' ' | sed 's/ *$//')"
  if [ "$got" != "$GATE_T_WAIVER_PRS" ]; then
    fail "${tag}: PR(s) [${got}] name no roadmap ticket and the waiver covers exactly [${GATE_T_WAIVER_PRS}]: a PR outside it is red, and a waived PR that now names a ticket makes the waiver a false record (remove it from the ruling only by a new operator ruling)"
  fi
  echo "GATE T ${tag} WAIVED: PR(s) ${2} name no roadmap ticket; waived by ruling: ${GATE_T_WAIVER_RULING}"
  return 0
}
