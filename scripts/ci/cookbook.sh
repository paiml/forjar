#!/usr/bin/env bash
# Fetches paiml/forjar-cookbook for gate D: `cookbook.sh newest|pinned <new dir>`.
#
# A pull request takes the commit named in scripts/ci/cookbook-pr-ref.txt, the
# one place that names it, so a recipe that breaks in the cookbook can not turn
# a forjar PR red. CI on main takes the newest cookbook. `make dogfood-release`
# does not come here: it reads the checkout beside the repository.
# WHO MOVES THE COMMIT: the PR that raises forjar's version, once per release,
# to the cookbook's head of that day. That PR is on the list, so gate D runs on it.
set -euo pipefail
which_one="${1:?newest or pinned}"
dir="${2:?target dir}"
case "$which_one" in
  newest) ref=refs/heads/master ;;
  pinned)
    ref="$(<"$(dirname "$0")/cookbook-pr-ref.txt")"
    if [[ ! "$ref" =~ ^[0-9a-f]{40}$ ]]; then
      echo "cookbook.sh: cookbook-pr-ref.txt must hold one full commit id" >&2
      exit 65
    fi
    ;;
  *) echo "cookbook.sh: '$which_one' is neither newest nor pinned" >&2; exit 64 ;;
esac
git init --quiet "$dir"
git -C "$dir" fetch --quiet --depth 1 https://github.com/paiml/forjar-cookbook "$ref"
git -C "$dir" checkout --quiet --detach FETCH_HEAD
echo "cookbook: ${which_one}, commit $(git -C "$dir" rev-parse HEAD)"
