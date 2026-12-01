#!/usr/bin/env bash
# Cargo-less falsifier for gate R's head-bound store check (forjar#1327).
#
# Builds a temp repo with a previous tag, one merged PR whose committed
# .quorum receipt is valid, a release tag at HEAD and an origin remote that
# serves it, then runs the REAL release-check.sh with stubbed gh, cargo and
# curl (the three network reads; everything else is git). Gate R must refuse
# in both cases below. Case 2 is the falsifier: with the store check removed,
# the committed receipt still clears the committed check, but DOGFOOD_STORE_TOKEN
# is never set; release-check.sh runs under `set -u` and dies with "unbound
# variable" before any GATE R line, so case 2 cannot see store=missing and fails.
#
# Not covered here: a GATE R PASS on a real release. This file checks only the
# two refusals. The PASS path is exercised with fixture store receipts by
# tests/falsification_dogfood_release_check_pr_window.rs. The falsifier runs as
# the dogfood-surface step of .github/workflows/ci.yml, not in the gate job, and
# no workflow runs it on the release tag.
#
# mutation: delete the dogfood_store_check call in release-check.sh; case 2 then dies with "unbound variable" and this falsifier fails.
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "${work:?}"' EXIT

# --- the network reads, stubbed: gh (release view, api, pr list), cargo, curl
shim="$work/shim"
mkdir -p "$shim"
cat > "$shim/gh" <<'STUB'
#!/usr/bin/env bash
case "$*" in
  *"release view"*) echo '{"tagName":"v9.9.9","isPrerelease":false,"isDraft":false}' ;;
  *"releases/latest"*) echo 'v9.9.9' ;;
  *"pr list"*) cat "$PR_FIXTURE" ;;
  *) echo "gh stub: unexpected: $*" >&2; exit 2 ;;
esac
STUB
cat > "$shim/cargo" <<'STUB'
#!/usr/bin/env bash
echo 'forjar = "9.9.9"    # stub'
STUB
cat > "$shim/curl" <<'STUB'
#!/usr/bin/env bash
echo '{"doc_status": true}'
STUB
chmod +x "$shim"/*

# --- the fixture repo
remote="$work/remote.git"
fx="$work/fx"
git init -q --bare "$remote"
mkdir -p "$fx/scripts" "$fx/docs/audits"
cp -R "$repo/scripts/dogfood" "$fx/scripts/"
cp "$repo/scripts/quorum-store-gate.sh" "$repo/scripts/quorum-models.json" "$fx/scripts/"
# crux-reconcile is not under test here: stub it to a pass, and owe a crux doc.
printf '#!/usr/bin/env bash\nexit 0\n' > "$fx/scripts/dogfood/crux-reconcile.sh"
cd "$fx"
git init -q -b main
git config core.hooksPath /dev/null
git config user.email tester@example.com
git config user.name tester
printf '[package]\nname = "forjar"\nversion = "9.9.9"\n' > Cargo.toml
echo "crux" > docs/audits/crux-9.9.9.md
git add -A
git commit -q -m "base: the gate, its judge, and the release Cargo.toml"
git tag v8.0.0

git checkout -q -b PMAT-999/harness-and-quorum
mkdir -p .quorum docs/audits
cat > .quorum/PMAT-999-harness-and-quorum.json <<'JSON'
{"quorum": {"lanes": ["a", "b", "c"], "judges": 3, "refuters_per_claim": 3,
  "claims_confirmed": 12, "claims_refuted": 2},
  "evidence": {"files": ["docs/audits/claims.md"]}}
JSON
echo "claims" > docs/audits/claims.md
git add -A
git commit -q -m "PR head carries its committed receipt" \
  -m "Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>"
head_sha="$(git rev-parse HEAD)"

git checkout -q main
git checkout -q "$head_sha" -- .quorum docs
git add -A
git commit -q -m "squash merge (#77)"
merge_sha="$(git rev-parse HEAD)"
git tag v9.9.9

git remote add origin "$remote"
git push -q origin main v8.0.0 v9.9.9
git fetch -q origin

export PR_FIXTURE="$work/prs.json"
cat > "$PR_FIXTURE" <<JSON
[{"number":77,"mergedAt":"2026-09-05T00:00:00Z","mergeCommit":{"oid":"$merge_sha"},"headRefName":"PMAT-999/harness-and-quorum","headRefOid":"$head_sha","title":"t","body":"b"}]
JSON
export PATH="$shim:$PATH" GH="$shim/gh"

mkdir -p "$work/store"

# Case 1: QUORUM_STORE unset. Gate R must refuse as UNMEASURED.
rc=0
out1="$(env -u QUORUM_STORE bash scripts/dogfood/release-check.sh 2>&1)" || rc=$?
if [ "$rc" -eq 0 ]; then
  echo "FALSIFIER FAIL case 1: gate R passed with QUORUM_STORE unset"
  exit 1
fi
case "$out1" in
  *"GATE R FAIL"*UNMEASURED*) ;;
  *) echo "FALSIFIER FAIL case 1: no GATE R FAIL UNMEASURED line: $out1"; exit 1 ;;
esac

# Case 2: the committed receipt passes, the store is EMPTY (no receipt for this
# head). Gate R must refuse with store=missing.
rc=0
out2="$(QUORUM_STORE="$work/store" bash scripts/dogfood/release-check.sh 2>&1)" || rc=$?
if [ "$rc" -eq 0 ]; then
  echo "FALSIFIER FAIL case 2: gate R passed with an empty store (the committed receipt alone)"
  exit 1
fi
case "$out2" in
  *"store=missing"*) ;;
  *) echo "FALSIFIER FAIL case 2: refusal does not name store=missing: $out2"; exit 1 ;;
esac

echo "gate-r store falsifier: ok (case 1 UNMEASURED, case 2 store=missing)"
