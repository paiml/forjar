#!/usr/bin/env bash
# Which releases gate T judges, and how it prints the others (forjar#1696).
# SOURCED, NOT RUN, by scripts/dogfood/tagged.sh, whose checks it calls.

# THE START VERSION, in this one place: releases from here on are judged, older
# ones are printed as history. Reason: hundreds of their PRs name no ticket and
# v1.34.2 to v1.38.0 have no dogfood receipt; neither can be written truthfully now
# (docs/audits/impl-PMAT-1696-receipt.md). No environment variable moves it.
DOGFOOD_JUDGED_FROM="v1.39.0"
DOGFOOD_HISTORY=0 DOGFOOD_HISTORY_FAULTY=0

# 0 when release $1 is judged, 1 when it is history. Versions, not text.
dogfood_is_judged() {
  [[ "${DOGFOOD_JUDGED_FROM:-}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] ||
    fail "the version releases are judged from is \"${DOGFOOD_JUDGED_FROM:-}\", not vX.Y.Z — UNMEASURED"
  dogfood_semver_ge "$1" "$DOGFOOD_JUDGED_FROM"
}

dogfood_history_fault() { DOGFOOD_FAULTS=$((DOGFOOD_FAULTS + 1)); echo "GATE T HISTORY $1 fault: $2"; }

# A check of the judged releases, "${@:2}", run on history release $1. What it
# prints is printed, its FAIL becomes a fault, and DOGFOOD_HISTORY_NOTE ends as
# "no fault" or "MISSING or faulty". A check that could not read its subject, or
# died, stays fatal. Not for `if`, `&&` or `||`: there bash drops errexit.
dogfood_history_check() {
  local tag="$1" out rc
  shift
  set +e; out="$(set -e; "$@")"; rc=$?; set -e
  DOGFOOD_HISTORY_NOTE="no fault"
  if [ "$rc" -eq 0 ]; then [ -z "$out" ] || echo "$out"; return 0; fi
  DOGFOOD_HISTORY_NOTE="MISSING or faulty"
  case "$out" in
    *UNMEASURED*) fail "${out##*GATE T FAIL }" ;;
    *"GATE T FAIL "*) dogfood_history_fault "$tag" "${out##*GATE T FAIL }" ;;
    *) fail "${tag}: $1 exited ${rc} with no verdict — UNMEASURED" ;;
  esac
}

# Release $1 with ledger row $2 (or ""): measured, compared, printed.
dogfood_history_release() {
  local tag="$1" row="$2" t open=0 receipts="not required" cookbook="not required"
  local -a prs tickets none unknown
  DOGFOOD_FAULTS=0
  dogfood_tag_date "$tag"; lower_tag_of "$tag"
  dogfood_prs_between "$LOWER" "$tag"; measured_prs; dogfood_window_tickets
  read -ra prs <<<"$MEASURED_PRS"; read -ra tickets <<<"$DOGFOOD_WINDOW_TICKETS"
  read -ra none <<<"$DOGFOOD_WINDOW_UNTICKETED"; read -ra unknown <<<"$DOGFOOD_WINDOW_STRAYS"
  if [ -z "$row" ]; then
    dogfood_history_fault "$tag" "no row in docs/roadmaps/releases.yaml"
    receipts="unknown" cookbook="unknown"
  else
    declared_list "$row" '[.cut]'; [ "$DECLARED" = "$DOGFOOD_TAG_DATE" ] || dogfood_history_fault "$tag" "the row's cut is not the tag's instant"
    declared_list "$row" '.prs'; [ "$DECLARED" = "$MEASURED_PRS" ] || dogfood_history_fault "$tag" "the row's prs are not the ones GitHub reports"
    declared_list "$row" '.tickets'; [ "$DECLARED" = "$DOGFOOD_WINDOW_TICKETS" ] || dogfood_history_fault "$tag" "the row's tickets are not the ones its PRs name"
    if dogfood_semver_ge "$tag" "$DOGFOOD_FLOOR"; then
      dogfood_history_check "$tag" receipts_of_release "$row" "$tag" "${tag#v}"
      receipts="$DOGFOOD_HISTORY_NOTE"
    fi
    if [ -n "${COOKBOOK_FLOOR:-}" ] && dogfood_semver_ge "$tag" "$COOKBOOK_FLOOR"; then
      dogfood_history_check "$tag" cookbook_of_release "$row" "$tag" "${tag#v}"
      cookbook="$DOGFOOD_HISTORY_NOTE"
    fi
  fi
  dogfood_history_check "$tag" labels_of_release "$tag" "$DOGFOOD_WINDOW_TICKETS"
  if dogfood_semver_ge "$tag" "$HARNESS_FLOOR" && [ $((${#none[@]} + ${#unknown[@]})) -gt 0 ]; then
    dogfood_history_fault "$tag" "PR(s) name no roadmap ticket or an unknown one: ${DOGFOOD_WINDOW_UNTICKETED} ${DOGFOOD_WINDOW_STRAYS}"
  fi
  for t in "${tickets[@]}"; do dogfood_row_status "$t"
    case "$DOGFOOD_ROW_STATUS" in completed|cancelled) ;; *) open=$((open + 1)) ;; esac; done
  [ "$open" -eq 0 ] || dogfood_history_fault "$tag" "${open} of its ticket(s) do not say completed"
  DOGFOOD_HISTORY=$((DOGFOOD_HISTORY + 1))
  [ "$DOGFOOD_FAULTS" -eq 0 ] || DOGFOOD_HISTORY_FAULTY=$((DOGFOOD_HISTORY_FAULTY + 1))
  echo "GATE T HISTORY ${tag} cut ${DOGFOOD_TAG_DATE}: ${#prs[@]} PR(s), ${#tickets[@]} ticket(s), ${#none[@]} PR(s) name no ticket, ${#unknown[@]} an unknown one, ${open} ticket(s) not marked completed, receipts ${receipts}, cookbook ${cookbook}; ${DOGFOOD_FAULTS} fault(s), not judged (before ${DOGFOOD_JUDGED_FROM})"
}
