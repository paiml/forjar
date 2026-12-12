#!/usr/bin/env bash
# lint-dp1-dp5-release.sh -- Enforce DP-1 (no tag-time ceremony, R283/R311a) and
# DP-5 (no nightly prereleases R297/R298a; stable vX.Y.Z tags publish full
# non-draft non-prerelease --latest GitHub Releases) in paiml/forjar.
#
# Usage:
#   bash scripts/lint-dp1-dp5-release.sh [--root DIR]
#   bash scripts/lint-dp1-dp5-release.sh --self-test
#   bash scripts/lint-dp1-dp5-release.sh --falsify-revert [--root DIR]
#
# Exit codes:
#   0  all DP-1/DP-5 invariants hold (or self-test / falsifier passed)
#   1  one or more invariants failed (or vacuous scan)
#   2  usage or environment error
set -uo pipefail

SELF_PATH=$(readlink -f -- "${BASH_SOURCE[0]}") || exit 2
SCRIPT_DIR=${SELF_PATH%/*}
DEFAULT_ROOT=${SCRIPT_DIR%/scripts}

_LINT_TMPDIRS=()
cleanup_tmpdirs() {
  local d
  for d in ${_LINT_TMPDIRS[@]+"${_LINT_TMPDIRS[@]}"}; do
    if [ -n "${d}" ] && [ -d "${d}" ]; then
      rm -rf -- "${d}"
    fi
  done
}
trap cleanup_tmpdirs EXIT

# Sets NEW_TMPDIR. Not echoed: a $(...) caller would lose the cleanup registration.
mk_tmpdir() {
  local d
  d=$(mktemp -d) || return 2
  case "${d}" in
    /tmp/*|/var/folders/*|"${TMPDIR:-/tmp}"/*) ;;
    *) printf 'lint-dp1-dp5-release: refused tmpdir outside temp root: %s\n' "${d}" >&2; return 2 ;;
  esac
  case "${d}" in
    *..*) printf 'lint-dp1-dp5-release: refused tmpdir with ..: %s\n' "${d}" >&2; return 2 ;;
  esac
  _LINT_TMPDIRS+=("${d}")
  NEW_TMPDIR="${d}"
}

usage() {
  cat >&2 <<'EOF'
usage: lint-dp1-dp5-release.sh [--root DIR]
       lint-dp1-dp5-release.sh --self-test
       lint-dp1-dp5-release.sh --falsify-revert [--root DIR]
EOF
  exit 2
}

# Strip YAML/shell full-line comments and trailing whitespace+# comments outside quotes.
strip_comments() {
  local file="$1"
  awk '
    /^[[:space:]]*#/ { print ""; next }
    {
      s = $0
      in_sq = 0
      in_dq = 0
      out = ""
      n = length(s)
      for (i = 1; i <= n; i++) {
        c = substr(s, i, 1)
        prev = (i > 1) ? substr(s, i - 1, 1) : ""
        if (c == "\047" && !in_dq) {
          in_sq = !in_sq
        } else if (c == "\"" && !in_sq && prev != "\\") {
          in_dq = !in_dq
        } else if (c == "#" && !in_sq && !in_dq && (i == 1 || prev == " " || prev == "\t")) {
          break
        }
        out = out c
      }
      print out
    }
  ' "${file}"
}

# Extract executable run: step lines (with job name prefix) from a comment-stripped workflow.
# Output format: <job>\t<joined_command_line>
# Joins backslash-continued lines inside run: blocks and skips pure echo/printf lines only when
# checking positive requirements (ceremony check inspects all run lines).
extract_run_lines() {
  local file="$1"
  strip_comments "${file}" | awk '
    function ind(s) { match(s, /^ */); return RLENGTH }
    {
      line = $0
      if (line ~ /^[[:space:]]*$/) {
        if (in_block && buf != "") {
          printf "%s\t%s\n", job, buf
          buf = ""
        }
        next
      }
      ci = ind(line)
      if (in_block) {
        if (ci >= block_min_ind) {
          t = line
          sub(/^[[:space:]]+/, "", t)
          if (t ~ /\\$/) {
            sub(/\\$/, "", t)
            buf = (buf == "" ? t : buf " " t)
          } else {
            buf = (buf == "" ? t : buf " " t)
            printf "%s\t%s\n", job, buf
            buf = ""
          }
          next
        } else {
          if (buf != "") {
            printf "%s\t%s\n", job, buf
            buf = ""
          }
          in_block = 0
        }
      }
      if (ci == 0) {
        in_jobs = (line ~ /^jobs:[[:space:]]*$/)
        job = ""
        next
      }
      if (!in_jobs) next
      if (ci == 2 && line ~ /^  [A-Za-z0-9_-]+:[[:space:]]*$/) {
        job = line
        sub(/^  /, "", job)
        sub(/:.*/, "", job)
        next
      }
      if (job == "") next
      if (line ~ /^[[:space:]]*(-[[:space:]]+)?run:[[:space:]]*[|>][-+0-9]*[[:space:]]*$/) {
        in_block = 1
        # The body is indented past the `run` KEY, not past a leading `- `: sibling
        # keys of a `- run:` step are not commands.
        match(line, /run:/)
        block_min_ind = RSTART
        buf = ""
        next
      }
      if (line ~ /^[[:space:]]*(-[[:space:]]+)?run:[[:space:]]*[^|>[:space:]]/) {
        t = line
        sub(/^[[:space:]]*(-[[:space:]]+)?run:[[:space:]]*/, "", t)
        gsub(/^["\047]|["\047]$/, "", t)
        printf "%s\t%s\n", job, t
      }
    }
    END {
      if (buf != "") printf "%s\t%s\n", job, buf
    }
  '
}

# awk: pure_print(line) is true only for an echo/printf that runs nothing else. A negative
# check may skip such a line (it is a message); a chained command or a substitution is not
# one. Positive checks still skip every echo/printf-led line, which fails closed.
AWK_PURE_PRINT='
function pure_print(s,   i, n, c, sq, dq) {
  if (s !~ /^[[:space:]]*(echo|printf)[[:space:]]/) return 0
  n = length(s)
  for (i = 1; i <= n; i++) {
    c = substr(s, i, 1)
    if (sq) { if (c == "\047") sq = 0; continue }
    if (c == "\\") { i++; continue }
    if (c == "\047" && !dq) { sq = 1; continue }
    if (c == "\"") { dq = !dq; continue }
    if (c == "`" || (c == "$" && substr(s, i + 1, 1) == "(")) return 0
    if (dq) continue
    if (c == "&" && substr(s, i - 1, 1) == ">") continue
    if (index(";&|()", c)) return 0
  }
  return 1
}
'

_CHECK_FAILS=0
fail_msg() {
  printf 'FAIL  %s\n' "$1" >&2
  _CHECK_FAILS=$((_CHECK_FAILS + 1))
}

# Check a single repository root. Returns 0 on PASS, 1 on FAIL.
check_repo() {
  local root="$1"
  local wf_dir="${root}/.github/workflows"
  local rel_wf="${wf_dir}/release.yml"
  local bin_wf="${wf_dir}/binary-release.yml"
  local nightly_wf="${wf_dir}/nightly.yml"
  local forjar_cfg="${root}/deploy/forjar/dp1-dp5-release.yaml"
  local wf_count=0
  local rel_lines=0
  local wf stripped run_lines bin_runs cfg_stripped
  _CHECK_FAILS=0

  # 1. Anti-vacuity: workflow directory and release.yml must exist and be non-empty.
  if [ ! -d "${wf_dir}" ]; then
    fail_msg "anti-vacuity: missing ${wf_dir}"
    return 1
  fi
  for wf in "${wf_dir}"/*.yml "${wf_dir}"/*.yaml; do
    if [ -f "${wf}" ]; then
      wf_count=$((wf_count + 1))
    fi
  done
  if [ "${wf_count}" -lt 1 ]; then
    fail_msg "anti-vacuity: 0 workflow files found under ${wf_dir}"
    return 1
  fi
  if [ ! -s "${rel_wf}" ]; then
    fail_msg "anti-vacuity: missing or empty ${rel_wf}"
    return 1
  fi
  rel_lines=$(wc -l < "${rel_wf}")

  # 2. R297/R298a: nightly.yml must be retired, and no workflow may publish a nightly release.
  if [ -e "${nightly_wf}" ]; then
    fail_msg "R297/R298a: ${nightly_wf} must be retired (causes live nightly prerelease breach)"
  fi
  for wf in "${wf_dir}"/*.yml "${wf_dir}"/*.yaml; do
    [ -f "${wf}" ] || continue
    stripped=$(strip_comments "${wf}")
    if awk '
      /tag_name:[[:space:]]*["\047]?nightly["\047]?([[:space:]]|$)/ { hit = 1 }
      /gh[[:space:]]+release[[:space:]]+(create|edit|upload)[[:space:]]+["\047]?nightly(["\047[:space:]]|$)/ { hit = 1 }
      END { exit(hit ? 0 : 1) }
    ' <<< "${stripped}"; then
      fail_msg "R297/R298a: ${wf##*/} publishes a nightly GitHub release"
    fi
  done

  stripped=$(strip_comments "${rel_wf}")
  run_lines=$(extract_run_lines "${rel_wf}")

  # 3. Fail-closed: no continue-on-error: true in release.yml.
  if awk '/^[[:space:]]*continue-on-error:[[:space:]]*true([[:space:]]|$)/ { hit = 1 } END { exit(hit ? 0 : 1) }' <<< "${stripped}"; then
    fail_msg "R283: release.yml carries continue-on-error: true"
  fi

  # 4. Permissions: release.yml must declare actions: read (or write) and contents: write.
  if ! awk '
    /^permissions:[[:space:]]*$/ { in_p = 1; next }
    /^[^[:space:]]/ { in_p = 0 }
    in_p && /^[[:space:]]+actions:[[:space:]]*(read|write)([[:space:]]|$)/ { ok_a = 1 }
    in_p && /^[[:space:]]+contents:[[:space:]]*write([[:space:]]|$)/ { ok_c = 1 }
    END { exit((ok_a && ok_c) ? 0 : 1) }
  ' <<< "${stripped}"; then
    fail_msg "R283: release.yml permissions must include both contents: write and actions: read (or write)"
  fi

  # 4b. A job-level permissions: block REPLACES the top-level one, so it must grant the
  #     same. Anything unreadable here (e.g. a flow mapping) grants nothing: fail closed.
  if ! awk '
    /^[^[:space:]]/ { in_jobs = ($0 ~ /^jobs:[[:space:]]*$/); job = ""; in_p = 0; next }
    !in_jobs || /^[[:space:]]*$/ { next }
    /^  [^[:space:]]/ { job = $1; sub(/:.*/, "", job); in_p = 0; next }
    /^    [^[:space:]]/ {
      in_p = 0
      if ($1 != "permissions:") next
      declared[job] = 1
      if (NF == 1) in_p = 1
      else if ($2 == "write-all") { a[job] = 1; r[job] = 1; w[job] = 1 }
      else if ($2 == "read-all") { a[job] = 1; r[job] = 1 }
      next
    }
    in_p && $1 == "actions:" && $2 ~ /^(read|write)$/ { a[job] = 1 }
    in_p && $1 == "contents:" && $2 ~ /^(read|write)$/ { r[job] = 1 }
    in_p && $1 == "contents:" && $2 == "write" { w[job] = 1 }
    END {
      if (declared["verify"] && !(a["verify"] && r["verify"])) exit 1
      if (declared["publish-release"] && !w["publish-release"]) exit 1
    }
  ' <<< "${stripped}"; then
    fail_msg "R283/DP-5b: a job-level permissions: block drops actions: read (verify) or contents: write (publish-release)"
  fi

  # 5. DP-5a: release.yml must explicitly reject nightly* and build-* tags before release steps.
  if ! awk -F '\t' '
    $1 == "verify" {
      line = $2
      if (line ~ /^[[:space:]]*(echo|printf)[[:space:]]/) next
      if (line ~ /nightly\*/ && line ~ /build-\*/) hit = 1
    }
    END { exit(hit ? 0 : 1) }
  ' <<< "${run_lines}"; then
    fail_msg "DP-5a: release.yml verify job must reject nightly* and build-* tags"
  fi

  # 6. DP-5a: release.yml must enforce strict stable semver (no prerelease suffix on vX.Y.Z).
  if ! awk -F '\t' '
    $1 == "verify" {
      line = $2
      if (line ~ /^[[:space:]]*(echo|printf)[[:space:]]/) next
      if (line ~ /\^v\(\[0-9\]\+\\\.\[0-9\]\+\\\.\[0-9\]\+\)\$/ || line ~ /\^v\[0-9\]\+\\\.\[0-9\]\+\\\.\[0-9\]\+\$/) hit = 1
    }
    END { exit(hit ? 0 : 1) }
  ' <<< "${run_lines}"; then
    fail_msg "DP-5a: release.yml verify job must require strict stable vX.Y.Z semver (no prerelease suffix)"
  fi

  # 7. R283: release.yml verify job must fetch/check origin/main ancestry AND green ci.yml provenance.
  if ! awk -F '\t' '
    $1 == "verify" {
      line = $2
      if (line ~ /^[[:space:]]*(echo|printf)[[:space:]]/) next
      if (line ~ /git[[:space:]]+merge-base[[:space:]]+--is-ancestor/ && line ~ /origin\/main/) {
        if (line ~ /\|\|[[:space:]]*(true|:)([[:space:];]|$)/) masked = 1
        else hit = 1
      }
    }
    END { exit((hit && !masked) ? 0 : 1) }
  ' <<< "${run_lines}"; then
    fail_msg "R283: release.yml verify job must enforce unmasked git merge-base --is-ancestor against origin/main"
  fi

  if ! awk -F '\t' '
    $1 == "verify" {
      line = $2
      if (line ~ /^[[:space:]]*(echo|printf)[[:space:]]/) next
      if (line ~ /actions\/workflows\/ci\.yml\/runs/ && line ~ /branch=main/ && line ~ /[?&]event=push&/ && line ~ /head_sha=/) {
        if (line ~ /\|\|[[:space:]]*(true|:)([[:space:];]|$)/) masked = 1
        else hit_api = 1
      }
      if (line ~ /conclusion[[:space:]]*==[[:space:]]*"success"/) hit_ok = 1
    }
    END { exit((hit_api && hit_ok && !masked) ? 0 : 1) }
  ' <<< "${run_lines}"; then
    fail_msg "R283: release.yml verify job must verify a completed green ci.yml PUSH run on branch=main for head_sha"
  fi

  # A workflow_dispatch run starts from a branch, so HEAD is not the tag's commit.
  if ! awk -F '\t' '
    $1 == "verify" && $2 ~ /^[[:space:]]*TAG_SHA=/ {
      if ($2 ~ /rev-parse[[:space:]]+--verify[[:space:]]+"refs\/tags\/\$\{RELEASE_TAG\}\^\{commit\}"\)[[:space:]]*$/) hit = 1
      else other = 1
    }
    END { exit((hit && !other) ? 0 : 1) }
  ' <<< "${run_lines}"; then
    fail_msg "R283: release.yml verify job must resolve TAG_SHA from refs/tags/\${RELEASE_TAG}, not from HEAD"
  fi

  # 7b. forjar#1757: the verify job must run this guard from a checkout of github.sha (the
  #     commit that supplies the running workflow), never from the tag's tree.
  if ! awk '
    /^[^[:space:]]/ { in_jobs = ($0 ~ /^jobs:[[:space:]]*$/); job = ""; next }
    in_jobs && /^  [^[:space:]]/ { job = $1; sub(/:.*/, "", job); at_sha = 0; next }
    job != "verify" { next }
    /^      - / { in_checkout = 0 }
    /uses:[[:space:]]*actions\/checkout@/ { in_checkout = 1; at_sha = 0; next }
    in_checkout && /^[[:space:]]+ref:[[:space:]]*\$\{\{[[:space:]]*github\.sha[[:space:]]*\}\}[[:space:]]*$/ { at_sha = 1; next }
    /^[[:space:]]*(run:[[:space:]]*)?bash scripts\/lint-dp1-dp5-release\.sh[[:space:]]*$/ {
      if (at_sha) ok = 1
      else bad = 1
    }
    END { exit((ok && !bad) ? 0 : 1) }
  ' <<< "${stripped}"; then
    fail_msg "forjar#1757: release.yml verify job must run the DP-1/DP-5 guard from a checkout of \${{ github.sha }}"
  fi

  # 8. DP-1 / R311a: ZERO tag-time test/clippy/fmt/coverage/audit ceremony in release.yml.
  if awk -F '\t' "${AWK_PURE_PRINT}"'
    {
      line = $2
      if (pure_print(line)) next
      if (line ~ /(^|[[:space:];&|(])cargo([[:space:]]+\+[^[:space:]]+)?[[:space:]]+(test|nextest|clippy|fmt|llvm-cov|tarpaulin|audit)([[:space:];&|)]|$)/) {
        printf "CEREMONY %s: %s\n", $1, line > "/dev/stderr"
        hit = 1
      }
      if (line ~ /(^|[[:space:];&|(])cargo([[:space:]]+\+[^[:space:]]+)?[[:space:]]+package([[:space:]]|$)/ && line !~ /--no-verify/) {
        printf "CEREMONY %s: cargo package without --no-verify: %s\n", $1, line > "/dev/stderr"
        hit = 1
      }
    }
    END { exit(hit ? 0 : 1) }
  ' <<< "${run_lines}"; then
    fail_msg "DP-1/R311a: release.yml runs tag-time test/lint/fmt/package-verify ceremony"
  fi

  # 9. DP-5b: release.yml must NEVER set --prerelease (bare or =true) or prerelease: true.
  if awk -F '\t' "${AWK_PURE_PRINT}"'
    {
      line = $2
      if (pure_print(line)) next
      if (line ~ /--prerelease([^=]|=true|$)/) hit = 1
    }
    END { exit(hit ? 0 : 1) }
  ' <<< "${run_lines}" || awk '/^[[:space:]]*prerelease:[[:space:]]*true([[:space:]]|$)/ { hit = 1 } END { exit(hit ? 0 : 1) }' <<< "${stripped}"; then
    fail_msg "DP-5b: release.yml sets --prerelease (bare or true); stable releases must be full non-prerelease"
  fi

  # 10. DP-5b: publish-release must un-draft and mark --prerelease=false --latest, and assert full + /releases/latest.
  if ! awk -F '\t' '
    $1 == "publish-release" {
      line = $2
      if (line ~ /^[[:space:]]*(echo|printf)[[:space:]]/) next
      if (line ~ /gh[[:space:]]+release[[:space:]]+edit/ && line ~ /--draft=false/ && line ~ /--prerelease=false/ && line ~ /--latest([[:space:]]|$)/) {
        if (line ~ /\|\|[[:space:]]*(true|:)([[:space:];]|$)/) masked = 1
        else hit_edit = 1
      }
      if (line ~ /gh[[:space:]]+release[[:space:]]+edit/ && line ~ /--latest=false([[:space:]]|$)/) hit_keep = 1
      if (line ~ /sort[[:space:]]+-V/) hit_order = 1
      if (line ~ /prerelease=false draft=false/) hit_state = 1
      if (line ~ /releases\/latest/) hit_latest = 1
    }
    END { exit((hit_edit && hit_keep && hit_order && hit_state && hit_latest && !masked) ? 0 : 1) }
  ' <<< "${run_lines}"; then
    fail_msg "DP-5b: release.yml publish-release must give --latest only to the highest stable vX.Y.Z (sort -V; --latest=false otherwise) and verify prerelease=false draft=false + releases/latest"
  fi

  # 11. binary-release.yml (if present): must reject nightly*/build-*, never pass --prerelease
  #     (bare or true), and never pass unconditional --latest (PMAT-534: backfill must pass --latest=false).
  if [ -f "${bin_wf}" ]; then
    bin_runs=$(extract_run_lines "${bin_wf}")
    if ! awk -F '\t' '
      {
        line = $2
        if (line ~ /^[[:space:]]*(echo|printf)[[:space:]]/) next
        if (line ~ /nightly\*/ && line ~ /build-\*/) hit = 1
      }
      END { exit(hit ? 0 : 1) }
    ' <<< "${bin_runs}"; then
      fail_msg "DP-5a: binary-release.yml must reject nightly* and build-* tags"
    fi
    if awk -F '\t' "${AWK_PURE_PRINT}"'
      {
        line = $2
        if (pure_print(line)) next
        if (line ~ /--prerelease([^=]|=true|$)/) hit = 1
      }
      END { exit(hit ? 0 : 1) }
    ' <<< "${bin_runs}"; then
      fail_msg "DP-5b: binary-release.yml must not pass --prerelease on stable backfill releases"
    fi
    if awk -F '\t' "${AWK_PURE_PRINT}"'
      {
        line = $2
        if (pure_print(line)) next
        if (line ~ /--latest([^=]|=true|$)/) hit = 1
      }
      END { exit(hit ? 0 : 1) }
    ' <<< "${bin_runs}"; then
      fail_msg "PMAT-534: binary-release.yml must not pass unconditional --latest on backfill releases (would hijack /releases/latest)"
    fi
    if ! awk -F '\t' '
      {
        line = $2
        if (line ~ /^[[:space:]]*(echo|printf)[[:space:]]/) next
        if (line ~ /gh[[:space:]]+release[[:space:]]+create/ && line ~ /--latest=false([[:space:]]|$)/ && line ~ /--draft([[:space:]]|$)/) hit = 1
      }
      END { exit(hit ? 0 : 1) }
    ' <<< "${bin_runs}"; then
      fail_msg "PMAT-534: binary-release.yml gh release create must explicitly pass --draft and --latest=false"
    fi
    if ! awk -F '\t' '
      $1 == "checksums" {
        line = $2
        if (line ~ /^[[:space:]]*(echo|printf)[[:space:]]/) next
        if (line ~ /--json[[:space:]]+isDraft/) hit_chk = 1
        if (line ~ /gh[[:space:]]+release[[:space:]]+edit/ && line ~ /--draft=false([[:space:]]|$)/ && line ~ /--latest=false([[:space:]]|$)/) hit_edit = 1
      }
      END { exit((hit_chk && hit_edit) ? 0 : 1) }
    ' <<< "${bin_runs}"; then
      fail_msg "PMAT-232/534: binary-release.yml checksums must check live isDraft and un-draft with --draft=false --latest=false after uploading SHA256SUMS"
    fi
  fi

  # 12. Forjar declarative guard manifest must exist and wire this lint script.
  if [ ! -s "${forjar_cfg}" ]; then
    fail_msg "forjar-guard: missing or empty ${forjar_cfg}"
  else
    cfg_stripped=$(strip_comments "${forjar_cfg}")
    if ! awk '
      /forjar-dp1-dp5-release-guard:/ { ok_name = 1 }
      /completion_check:[[:space:]]*["\047]?bash scripts\/lint-dp1-dp5-release\.sh["\047]?/ { ok_chk = 1 }
      END { exit((ok_name && ok_chk) ? 0 : 1) }
    ' <<< "${cfg_stripped}"; then
      fail_msg "forjar-guard: ${forjar_cfg} must declare forjar-dp1-dp5-release-guard with completion_check: bash scripts/lint-dp1-dp5-release.sh"
    fi
  fi

  # 13. forjar#2094: a build leg with no archive must fail; checksums must require one archive
  #     for every build-matrix target and name each missing one; a cargo metadata pipeline in a
  #     build leg must run under pipefail, so a failed listing fails the leg.
  gaps=$(awk '
    /^  [A-Za-z0-9_-]+:[[:space:]]*$/ { job = $1; sub(/:$/, "", job) }
    job == "build-binaries" && /^[[:space:]]*-[[:space:]]+target:[[:space:]]/ { want[$3] = 1; ntargets++ }
    job == "build-binaries" && /if-no-files-found:[[:space:]]*error([[:space:]]|$)/ { upload_ok = 1 }
    job == "checksums" && /for t in / {
      line = $0
      sub(/.*for t in /, "", line)
      sub(/;.*/, "", line)
      n = split(line, arr, /[[:space:]]+/)
      for (i = 1; i <= n; i++) if (arr[i] != "") listed[arr[i]] = 1
    }
    END {
      if (!upload_ok) print "upload-without-if-no-files-found"
      if (ntargets == 0) print "no-build-matrix-targets"
      for (t in want) if (!(t in listed)) print "checksums-missing-" t
      # Reverse (forjar#2098): a listed target with no build-matrix leg is a stale list.
      for (t in listed) if (!(t in want)) print "checksums-unknown-" t
    }
  ' <<< "${stripped}")
  if [ -n "${gaps}" ]; then
    fail_msg "forjar#2094: release.yml must fail a leg with no archive and require one archive per build target, both ways (${gaps//$'\n'/, })"
  fi
  # extract_run_lines emits one record per command line, so pipefail is matched job-wide.
  if awk -F '\t' '
    $1 == "build-binaries" && $2 ~ /cargo metadata/ && $2 ~ /\|/ { piped = 1 }
    $1 == "build-binaries" && $2 ~ /pipefail/ { pf = 1 }
    END { exit(piped && !pf ? 0 : 1) }
  ' <<< "${run_lines}"; then
    fail_msg "forjar#2094: a build-binaries step pipes cargo metadata without pipefail, so a failed listing passes the leg"
  fi

  # 14. forjar#2098: the verify job's bincheck step sets has_binaries, which gates build,
  #     checksums and dist. It must run under pipefail so a failed cargo metadata fails the
  #     step, and must reject an empty or non-numeric count instead of reading it as false.
  if ! awk '
    /^      - / { in_bc = 0 }
    /^        id: bincheck[[:space:]]*$/ { in_bc = 1; next }
    in_bc && /set -euo pipefail/ { pf = 1 }
    in_bc && /case "\$HAS_BINS" in/ { cs = 1 }
    in_bc && /^[[:space:]]*\047\047\|\*\[!0-9\]\*\)/ { guard = 1 }
    END { exit((pf && cs && guard) ? 0 : 1) }
  ' <<< "${stripped}"; then
    fail_msg "forjar#2098: release.yml bincheck step must run under set -euo pipefail and reject an empty or non-numeric binary count"
  fi

  if [ "${_CHECK_FAILS}" -gt 0 ]; then
    printf 'DP1-DP5 GUARD FAIL (%s finding(s); scanned %s workflow(s), release.yml %s lines)\n' \
      "${_CHECK_FAILS}" "${wf_count}" "${rel_lines}" >&2
    return 1
  fi
  printf 'DP1-DP5 GUARD PASS (scanned %s workflow(s), release.yml %s lines)\n' \
    "${wf_count}" "${rel_lines}"
  return 0
}

write_good_fixture() {
  local dir="$1"
  mkdir -p "${dir}/.github/workflows" "${dir}/deploy/forjar"
  cat > "${dir}/.github/workflows/release.yml" <<'YAML'
name: Release
on:
  push:
    tags: ['v*']
permissions:
  contents: write
  actions: read
jobs:
  verify:
    runs-on: [self-hosted, clean-room, X64]
    steps:
      - uses: actions/checkout@v4
        with:
          ref: ${{ github.sha }}
      - name: DP-1/DP-5 release guard
        run: |
          bash scripts/lint-dp1-dp5-release.sh
      - uses: actions/checkout@v4
        with:
          ref: refs/tags/${{ env.RELEASE_TAG }}
          fetch-depth: 0
      - name: Parse tag and verify version
        run: |
          TAG="${RELEASE_TAG}"
          case "$TAG" in
            nightly*|build-*) echo "::error::forbidden tag"; exit 1 ;;
          esac
          if [[ "$TAG" =~ ^v([0-9]+\.[0-9]+\.[0-9]+)$ ]]; then
            echo "ok"
          else
            exit 1
          fi
      - name: Detect binary targets
        id: bincheck
        run: |
          set -euo pipefail
          HAS_BINS=$(cargo metadata --format-version 1 --no-deps \
            | jq '[.packages[].targets[] | select(.kind[] == "bin")] | length')
          case "$HAS_BINS" in
            ''|*[!0-9]*)
              echo "::error::cannot read a binary target count (got '$HAS_BINS')"
              exit 1
              ;;
          esac
          echo "has_binaries=$( [ "$HAS_BINS" -gt 0 ] && echo true || echo false )" >> "$GITHUB_OUTPUT"
      - name: Verify main ancestry and clean-room CI provenance
        run: |
          TAG_SHA=$(git rev-parse --verify "refs/tags/${RELEASE_TAG}^{commit}")
          git fetch --no-tags origin main
          git merge-base --is-ancestor "$TAG_SHA" origin/main
          gh api "repos/${{ github.repository }}/actions/workflows/ci.yml/runs?branch=main&event=push&head_sha=${TAG_SHA}&status=completed&per_page=20" \
            --jq '[.workflow_runs[] | select(.conclusion == "success")] | length'
      - name: Verify package tarball
        run: cargo package --locked --no-verify --workspace
  create-release:
    needs: verify
    runs-on: [self-hosted, clean-room, X64, release]
    steps:
      - name: Create staging draft
        run: |
          gh release create "$RELEASE_TAG" \
            --title "$RELEASE_TAG" \
            --generate-notes \
            --verify-tag \
            --draft \
            --repo "${{ github.repository }}"
  publish-release:
    needs: [verify, create-release]
    runs-on: [self-hosted, clean-room, X64, release]
    steps:
      - name: Publish full latest release
        run: |
          published="$(gh api --paginate "repos/${{ github.repository }}/releases?per_page=100" --jq '.[].tag_name')"
          highest="$(printf '%s\n' "$RELEASE_TAG" "$published" | sort -V | tail -n 1)"
          if [ "$highest" != "$RELEASE_TAG" ]; then
            gh release edit "$RELEASE_TAG" \
              --draft=false \
              --prerelease=false \
              --latest=false \
              --repo "${{ github.repository }}"
          else
            gh release edit "$RELEASE_TAG" \
              --draft=false \
              --prerelease=false \
              --latest \
              --repo "${{ github.repository }}"
          fi
          state="$(gh release view "$RELEASE_TAG" --repo "${{ github.repository }}" --json isPrerelease,isDraft --jq '"prerelease=\(.isPrerelease) draft=\(.isDraft)"')"
          [ "$state" = "prerelease=false draft=false" ] || exit 1
          latest="$(gh api "repos/${{ github.repository }}/releases/latest" --jq '.tag_name')"
          [ "$latest" = "$RELEASE_TAG" ] || exit 1
  build-binaries:
    needs: [verify, create-release]
    strategy:
      matrix:
        include:
          - target: x86_64-unknown-linux-gnu
          - target: aarch64-apple-darwin
    runs-on: ${{ matrix.runner }}
    steps:
      - name: Discover binary names
        id: bins
        run: |
          set -euo pipefail
          BINS=$(cargo metadata --format-version 1 --no-deps | jq -r '.packages[].name')
          [ -n "$BINS" ] || { echo "::error::no binaries"; exit 1; }
          echo "names=$BINS" >> "$GITHUB_OUTPUT"
      - name: Upload artifacts
        uses: actions/upload-artifact@v4
        with:
          name: binaries-${{ matrix.target }}
          path: out/*.tar.gz
          if-no-files-found: error
  checksums:
    needs: [verify, build-binaries]
    runs-on: [self-hosted, clean-room, X64, release]
    steps:
      - name: Require one archive per build target
        env:
          VERSION: ${{ needs.verify.outputs.version }}
        run: |
          set -euo pipefail
          missing=0
          for t in x86_64-unknown-linux-gnu aarch64-apple-darwin; do
            compgen -G "*-${VERSION}-${t}.tar.gz" >/dev/null || { echo "::error::no archive for build target $t"; missing=1; }
          done
          [ "$missing" -eq 0 ]
YAML
  cat > "${dir}/.github/workflows/binary-release.yml" <<'YAML'
name: Binary Release
on:
  workflow_dispatch:
jobs:
  ensure-release:
    runs-on: [self-hosted, clean-room, X64, release]
    steps:
      - name: Validate tag
        run: |
          case "$TAG" in
            nightly*|build-*) exit 1 ;;
          esac
      - name: Create release
        run: |
          gh release create "$TAG" --draft --title "$TAG" --verify-tag --latest=false --repo "${{ github.repository }}"
  checksums:
    runs-on: [self-hosted, clean-room, X64, release]
    steps:
      - name: Un-draft after checksums
        run: |
          is_draft=$(gh release view "$TAG" --repo "${{ github.repository }}" --json isDraft --jq '.isDraft')
          if [ "$is_draft" = "true" ]; then
            gh release edit "$TAG" --draft=false --latest=false --repo "${{ github.repository }}"
          fi
YAML
  cat > "${dir}/deploy/forjar/dp1-dp5-release.yaml" <<'YAML'
version: "1.0"
name: forjar-dp1-dp5-release-guard
machines:
  localhost:
    hostname: localhost
    addr: 127.0.0.1
resources:
  forjar-dp1-dp5-release-guard:
    type: task
    machine: localhost
    command: "bash scripts/lint-dp1-dp5-release.sh --self-test && bash scripts/lint-dp1-dp5-release.sh"
    completion_check: "bash scripts/lint-dp1-dp5-release.sh"
YAML
}

_ST_CASES=0
_ST_FAILS=0
st_expect_rc() {
  local label="$1" want="$2" dir="$3" got=0
  _ST_CASES=$((_ST_CASES + 1))
  check_repo "${dir}" >/dev/null 2>&1 || got=$?
  if [ "${got}" -eq "${want}" ]; then
    printf '  ok   %s (rc=%s)\n' "${label}" "${got}"
  else
    printf '  FAIL %s: expected rc=%s, got rc=%s\n' "${label}" "${want}" "${got}" >&2
    _ST_FAILS=$((_ST_FAILS + 1))
  fi
}

run_self_test() {
  local base d
  _ST_CASES=0
  _ST_FAILS=0
  mk_tmpdir || exit 2
  base="${NEW_TMPDIR}"

  # 1. Baseline good fixture must PASS.
  d="${base}/good"
  write_good_fixture "${d}"
  st_expect_rc "good_baseline" 0 "${d}"

  # 2. Anti-vacuity: empty workflows dir must FAIL.
  d="${base}/vacuous"
  mkdir -p "${d}/.github/workflows"
  st_expect_rc "anti_vacuity_empty_workflows" 1 "${d}"

  # 3. Retired nightly.yml present must FAIL.
  d="${base}/has_nightly"
  write_good_fixture "${d}"
  printf 'name: Nightly\n' > "${d}/.github/workflows/nightly.yml"
  st_expect_rc "r297_nightly_yml_present" 1 "${d}"

  # 4. Another workflow publishing tag_name: nightly must FAIL.
  d="${base}/other_nightly"
  write_good_fixture "${d}"
  printf 'name: Sneaky\njobs:\n  r:\n    steps:\n      - uses: softprops/action-gh-release@v3\n        with:\n          tag_name: nightly\n' > "${d}/.github/workflows/sneaky.yml"
  st_expect_rc "r298a_other_workflow_nightly_release" 1 "${d}"

  # 5. Missing nightly*/build-* rejection must FAIL.
  d="${base}/no_tag_reject"
  write_good_fixture "${d}"
  sed -i '/nightly\*|build-\*/d' "${d}/.github/workflows/release.yml"
  st_expect_rc "dp5a_missing_nightly_build_reject" 1 "${d}"

  # 6. Missing origin/main ancestry check must FAIL.
  d="${base}/no_ancestry"
  write_good_fixture "${d}"
  sed -i '/merge-base --is-ancestor/d' "${d}/.github/workflows/release.yml"
  st_expect_rc "r283_missing_main_ancestry" 1 "${d}"

  # 7. Masked ancestry check (|| true) must FAIL.
  d="${base}/masked_ancestry"
  write_good_fixture "${d}"
  sed -i 's/origin\/main/origin\/main || true/' "${d}/.github/workflows/release.yml"
  st_expect_rc "r283_masked_ancestry_or_true" 1 "${d}"

  # 8. Missing ci.yml green provenance check must FAIL.
  d="${base}/no_ci_prov"
  write_good_fixture "${d}"
  sed -i '/workflows\/ci\.yml\/runs/d' "${d}/.github/workflows/release.yml"
  st_expect_rc "r283_missing_ci_provenance" 1 "${d}"

  # 9. Missing actions: read permission must FAIL.
  d="${base}/no_actions_perm"
  write_good_fixture "${d}"
  sed -i '/actions: read/d' "${d}/.github/workflows/release.yml"
  st_expect_rc "r283_missing_actions_read_perm" 1 "${d}"

  # 10. Tag-time cargo test ceremony must FAIL.
  d="${base}/ceremony_test"
  write_good_fixture "${d}"
  sed -i 's/cargo package --locked --no-verify --workspace/cargo test --locked/' "${d}/.github/workflows/release.yml"
  st_expect_rc "dp1_ceremony_cargo_test" 1 "${d}"

  # 11. Tag-time cargo clippy ceremony must FAIL.
  d="${base}/ceremony_clippy"
  write_good_fixture "${d}"
  sed -i 's/cargo package --locked --no-verify --workspace/cargo clippy -- -D warnings/' "${d}/.github/workflows/release.yml"
  st_expect_rc "dp1_ceremony_cargo_clippy" 1 "${d}"

  # 12. Tag-time cargo package without --no-verify must FAIL.
  d="${base}/ceremony_pkg"
  write_good_fixture "${d}"
  sed -i 's/--no-verify //' "${d}/.github/workflows/release.yml"
  st_expect_rc "dp1_ceremony_cargo_package_verify" 1 "${d}"

  # 13. Re-adding --prerelease (1-line revert) must FAIL.
  d="${base}/revert_prerelease"
  write_good_fixture "${d}"
  sed -i 's/--draft/--draft --prerelease/' "${d}/.github/workflows/release.yml"
  st_expect_rc "dp5b_revert_prerelease_flag" 1 "${d}"

  # 14. Dropping --latest (1-line revert) must FAIL.
  d="${base}/revert_no_latest"
  write_good_fixture "${d}"
  sed -i '/--latest/d' "${d}/.github/workflows/release.yml"
  st_expect_rc "dp5b_revert_drop_latest" 1 "${d}"

  # 15. Comment-only bypass for --latest and merge-base must FAIL.
  d="${base}/comment_bypass"
  write_good_fixture "${d}"
  sed -i 's/git merge-base --is-ancestor/# git merge-base --is-ancestor/' "${d}/.github/workflows/release.yml"
  st_expect_rc "comment_bypass_ancestry" 1 "${d}"

  # 16. continue-on-error: true in release.yml must FAIL.
  d="${base}/continue_on_error"
  write_good_fixture "${d}"
  sed -i '/name: Verify main ancestry/a\        continue-on-error: true' "${d}/.github/workflows/release.yml"
  st_expect_rc "r283_continue_on_error" 1 "${d}"

  # 17. Missing forjar guard yaml must FAIL.
  d="${base}/no_forjar_yaml"
  write_good_fixture "${d}"
  rm -f "${d}/deploy/forjar/dp1-dp5-release.yaml"
  st_expect_rc "forjar_guard_yaml_missing" 1 "${d}"

  # 18. binary-release.yml with --prerelease must FAIL.
  d="${base}/bin_prerelease"
  write_good_fixture "${d}"
  sed -i 's/--latest=false/--latest=false --prerelease/' "${d}/.github/workflows/binary-release.yml"
  st_expect_rc "dp5b_binary_release_prerelease" 1 "${d}"

  # 19. binary-release.yml with unconditional --latest must FAIL (PMAT-534).
  d="${base}/bin_uncond_latest"
  write_good_fixture "${d}"
  sed -i 's/--latest=false/--latest/' "${d}/.github/workflows/binary-release.yml"
  st_expect_rc "pmat534_binary_release_unconditional_latest" 1 "${d}"

  # 20. binary-release.yml omitting --latest=false on gh release create must FAIL (PMAT-534).
  d="${base}/bin_no_latest_false"
  write_good_fixture "${d}"
  sed -i 's/ --latest=false//' "${d}/.github/workflows/binary-release.yml"
  st_expect_rc "pmat534_binary_release_missing_latest_false" 1 "${d}"

  # 21. binary-release.yml omitting --draft on gh release create must FAIL (draft-until-assets).
  d="${base}/bin_no_draft"
  write_good_fixture "${d}"
  sed -i 's/ --draft / /' "${d}/.github/workflows/binary-release.yml"
  st_expect_rc "draft_until_assets_binary_release_missing_draft" 1 "${d}"

  # 22. binary-release.yml omitting checksums un-draft must FAIL.
  d="${base}/bin_no_undraft"
  write_good_fixture "${d}"
  sed -i '/gh release edit/d' "${d}/.github/workflows/binary-release.yml"
  st_expect_rc "pmat232_binary_release_missing_undraft" 1 "${d}"

  # 23+. Bypasses the guard accepted (review of forjar#1753 at 81ca0217).
  local rel=".github/workflows/release.yml" bin=".github/workflows/binary-release.yml"
  local pkg='cargo package --locked --no-verify --workspace'

  d="${base}/echo_chain_ceremony"
  write_good_fixture "${d}"
  sed -i "s/run: ${pkg}/run: echo testing \&\& cargo test --locked/" "${d}/${rel}"
  st_expect_rc "dp1_ceremony_chained_after_echo" 1 "${d}"

  d="${base}/echo_subst_ceremony"
  write_good_fixture "${d}"
  sed -i "s/run: ${pkg}/run: echo \"\$(cargo test --locked)\"/" "${d}/${rel}"
  st_expect_rc "dp1_ceremony_substituted_into_echo" 1 "${d}"

  d="${base}/printf_chain_prerelease"
  write_good_fixture "${d}"
  sed -i "s/run: ${pkg}/run: printf pub; gh release create \"\$TAG\" --prerelease/" "${d}/${rel}"
  st_expect_rc "dp5b_prerelease_chained_after_printf" 1 "${d}"

  d="${base}/echo_chain_bin_latest"
  write_good_fixture "${d}"
  sed -i 's/^          esac$/&\n          echo bf \&\& gh release create "$TAG" --latest/' "${d}/${bin}"
  st_expect_rc "pmat534_latest_chained_after_echo" 1 "${d}"

  d="${base}/echo_message_only"
  write_good_fixture "${d}"
  sed -i "s/run: ${pkg}/run: echo \"::error::never pass --prerelease; no cargo test here\" >\&2/" "${d}/${rel}"
  st_expect_rc "pure_echo_message_is_not_a_command" 0 "${d}"

  local hdr n=0
  for hdr in '|2' '|-2' '>2' '|2-'; do
    n=$((n + 1))
    d="${base}/indent_indicator_${n}"
    write_good_fixture "${d}"
    sed -i "s/run: ${pkg}/run: ${hdr}\n          cargo test --locked/" "${d}/${rel}"
    st_expect_rc "dp1_ceremony_in_block_header_${hdr}" 1 "${d}"
  done

  d="${base}/sibling_key"
  write_good_fixture "${d}"
  sed -i '/merge-base --is-ancestor/d' "${d}/${rel}"
  sed -i "s/^      - name: Verify package tarball\$/      - run: |\n          true\n        env:\n          NOTE: git merge-base --is-ancestor x origin\/main\n&/" "${d}/${rel}"
  st_expect_rc "sibling_key_of_dash_run_is_not_a_command" 1 "${d}"

  d="${base}/job_perm_verify"
  write_good_fixture "${d}"
  sed -i 's/^  verify:$/  verify:\n    permissions:\n      contents: read/' "${d}/${rel}"
  st_expect_rc "r283_job_permissions_drop_actions_read" 1 "${d}"

  d="${base}/job_perm_publish"
  write_good_fixture "${d}"
  sed -i 's/^  publish-release:$/  publish-release:\n    permissions: read-all/' "${d}/${rel}"
  st_expect_rc "dp5b_job_permissions_drop_contents_write" 1 "${d}"

  d="${base}/job_perm_ok"
  write_good_fixture "${d}"
  sed -i 's/^  verify:$/  verify:\n    permissions:\n      contents: read\n      actions: read/' "${d}/${rel}"
  st_expect_rc "job_permissions_that_still_grant_both" 0 "${d}"

  d="${base}/no_event_filter"
  write_good_fixture "${d}"
  sed -i 's/&event=push//' "${d}/${rel}"
  st_expect_rc "r283_provenance_accepts_pull_request_runs" 1 "${d}"

  d="${base}/head_not_tag"
  write_good_fixture "${d}"
  sed -i 's/TAG_SHA=.*/TAG_SHA=$(git rev-parse HEAD)/' "${d}/${rel}"
  st_expect_rc "r283_sha_from_head_not_tag" 1 "${d}"

  d="${base}/uncond_latest"
  write_good_fixture "${d}"
  sed -i '/--latest=false \\$/d' "${d}/${rel}"
  st_expect_rc "dp5b_publish_latest_is_unconditional" 1 "${d}"

  d="${base}/guard_from_tag"
  write_good_fixture "${d}"
  sed -i 's/ref: \${{ github\.sha }}/ref: refs\/tags\/${{ env.RELEASE_TAG }}/' "${d}/${rel}"
  st_expect_rc "gh1757_guard_runs_from_the_tag_tree" 1 "${d}"

  d="${base}/guard_removed"
  write_good_fixture "${d}"
  sed -i '/^          bash scripts\/lint-dp1-dp5-release\.sh$/d' "${d}/${rel}"
  st_expect_rc "gh1757_guard_step_removed" 1 "${d}"

  # 24-26. forjar#2094: a leg with no archive, a checksums list missing a target, and an
  #        unpiped cargo metadata listing must each FAIL.
  d="${base}/upload_no_fail_on_empty"
  write_good_fixture "${d}"
  sed -i '/if-no-files-found: error/d' "${d}/${rel}"
  st_expect_rc "gh2094_upload_without_if_no_files_found" 1 "${d}"

  d="${base}/checksums_misses_target"
  write_good_fixture "${d}"
  sed -i 's/ aarch64-apple-darwin; do/; do/' "${d}/${rel}"
  st_expect_rc "gh2094_checksums_misses_a_build_target" 1 "${d}"

  d="${base}/metadata_pipe_no_pipefail"
  write_good_fixture "${d}"
  sed -i '/^          set -euo pipefail$/d' "${d}/${rel}"
  st_expect_rc "gh2094_metadata_pipe_without_pipefail" 1 "${d}"

  # 27-29. forjar#2098: a matrix target dropped while checksums still lists it (reverse of
  #        check 13), a bincheck step without pipefail, and one without the empty/number guard.
  d="${base}/matrix_drops_target"
  write_good_fixture "${d}"
  sed -i '/- target: aarch64-apple-darwin$/d' "${d}/${rel}"
  st_expect_rc "gh2098_checksums_lists_target_absent_from_matrix" 1 "${d}"

  d="${base}/bincheck_no_pipefail"
  write_good_fixture "${d}"
  sed -i '/id: bincheck/,/has_binaries=/{/set -euo pipefail/d}' "${d}/${rel}"
  st_expect_rc "gh2098_bincheck_without_pipefail" 1 "${d}"

  d="${base}/bincheck_no_guard"
  write_good_fixture "${d}"
  sed -i '/case "\$HAS_BINS" in/,/esac/d' "${d}/${rel}"
  st_expect_rc "gh2098_bincheck_without_empty_guard" 1 "${d}"

  printf 'lint-dp1-dp5-release --self-test: %s case(s), %s failure(s)\n' "${_ST_CASES}" "${_ST_FAILS}"
  [ "${_ST_FAILS}" -eq 0 ]
}

_MUT_CASES=0
_MUT_FAILS=0
run_release_mutant() {
  local base="$1" snap="$2" label="$3" sed_expr="$4"
  local m="${base}/m_${_MUT_CASES}" rc=0
  _MUT_CASES=$((_MUT_CASES + 1))
  cp -a "${snap}" "${m}"
  sed -i -E "${sed_expr}" "${m}/.github/workflows/release.yml"
  check_repo "${m}" >/dev/null 2>&1 || rc=$?
  if [ "${rc}" -ne 0 ]; then
    printf '  ok   1-line revert caught: %s (rc=%s)\n' "${label}" "${rc}"
  else
    printf '  FAIL 1-line revert NOT caught: %s (rc=0)\n' "${label}" >&2
    _MUT_FAILS=$((_MUT_FAILS + 1))
  fi
}

# Explicit 1-line revert falsifier run against an isolated temp copy of the REAL repo.
run_falsify_revert() {
  local root="$1"
  local base snap m_n rc_n=0
  _MUT_CASES=0
  _MUT_FAILS=0
  mk_tmpdir || exit 2
  base="${NEW_TMPDIR}"
  snap="${base}/repo"
  mkdir -p "${snap}/.github/workflows" "${snap}/deploy/forjar"
  cp -a "${root}/.github/workflows/." "${snap}/.github/workflows/"
  if [ -f "${root}/deploy/forjar/dp1-dp5-release.yaml" ]; then
    cp -a "${root}/deploy/forjar/dp1-dp5-release.yaml" "${snap}/deploy/forjar/"
  fi

  if ! check_repo "${snap}" >/dev/null 2>&1; then
    printf 'FAIL  falsify-revert: baseline repo copy is not green; fix repo first\n' >&2
    return 1
  fi

  run_release_mutant "${base}" "${snap}" "drop --latest from release.yml" 's/--latest//g'
  run_release_mutant "${base}" "${snap}" "re-add --prerelease to gh release create" 's/--draft([[:space:]]|\\|$)/--draft --prerelease\1/'
  run_release_mutant "${base}" "${snap}" "remove origin/main ancestry check" '/merge-base --is-ancestor/d'
  run_release_mutant "${base}" "${snap}" "remove ci.yml provenance check" '/workflows\/ci\.yml\/runs/d'
  run_release_mutant "${base}" "${snap}" "inject tag-time cargo test ceremony" 's/cargo package --locked --no-verify --workspace/cargo test --locked/'
  run_release_mutant "${base}" "${snap}" "remove nightly*/build-* tag rejection" '/nightly\*\|build-\*/d'

  # Also test 1-line revert on binary-release.yml: unconditional --latest (PMAT-534)
  local m_b rc_b=0
  m_b="${base}/m_bin_latest"
  _MUT_CASES=$((_MUT_CASES + 1))
  cp -a "${snap}" "${m_b}"
  sed -i 's/--latest=false/--latest/' "${m_b}/.github/workflows/binary-release.yml"
  check_repo "${m_b}" >/dev/null 2>&1 || rc_b=$?
  if [ "${rc_b}" -ne 0 ]; then
    printf '  ok   1-line revert caught: binary-release.yml unconditional --latest (rc=%s)\n' "${rc_b}"
  else
    printf '  FAIL 1-line revert NOT caught: binary-release.yml unconditional --latest (rc=0)\n' >&2
    _MUT_FAILS=$((_MUT_FAILS + 1))
  fi

  # Also test 1-line revert on binary-release.yml: drop --draft on backfill create
  local m_bd rc_bd=0
  m_bd="${base}/m_bin_draft"
  _MUT_CASES=$((_MUT_CASES + 1))
  cp -a "${snap}" "${m_bd}"
  sed -i '/^[[:space:]]*--draft[[:space:]]*\\$/d' "${m_bd}/.github/workflows/binary-release.yml"
  check_repo "${m_bd}" >/dev/null 2>&1 || rc_bd=$?
  if [ "${rc_bd}" -ne 0 ]; then
    printf '  ok   1-line revert caught: binary-release.yml drop --draft (rc=%s)\n' "${rc_bd}"
  else
    printf '  FAIL 1-line revert NOT caught: binary-release.yml drop --draft (rc=0)\n' >&2
    _MUT_FAILS=$((_MUT_FAILS + 1))
  fi

  # Also test 1-file revert: restoring nightly.yml
  m_n="${base}/m_nightly"
  _MUT_CASES=$((_MUT_CASES + 1))
  cp -a "${snap}" "${m_n}"
  printf 'name: Nightly\n' > "${m_n}/.github/workflows/nightly.yml"
  check_repo "${m_n}" >/dev/null 2>&1 || rc_n=$?
  if [ "${rc_n}" -ne 0 ]; then
    printf '  ok   1-line revert caught: restore nightly.yml (rc=%s)\n' "${rc_n}"
  else
    printf '  FAIL 1-line revert NOT caught: restore nightly.yml (rc=0)\n' >&2
    _MUT_FAILS=$((_MUT_FAILS + 1))
  fi

  printf 'lint-dp1-dp5-release --falsify-revert: %s mutant(s), %s escaped\n' "${_MUT_CASES}" "${_MUT_FAILS}"
  [ "${_MUT_FAILS}" -eq 0 ]
}

main() {
  local mode="check"
  local root="${DEFAULT_ROOT}"
  while [ $# -gt 0 ]; do
    case "$1" in
      --self-test|--selftest) mode="self-test"; shift ;;
      --falsify-revert) mode="falsify-revert"; shift ;;
      --root)
        [ $# -ge 2 ] || usage
        root="$2"
        shift 2
        ;;
      -h|--help) usage ;;
      *) usage ;;
    esac
  done
  case "${mode}" in
    self-test) run_self_test ;;
    falsify-revert) run_falsify_revert "${root}" ;;
    check) check_repo "${root}" ;;
  esac
}

main "$@"
