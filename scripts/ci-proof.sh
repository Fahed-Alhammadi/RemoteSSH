#!/usr/bin/env bash
# Finds out whether GitHub has already tested these files, so that nothing is tested twice and
# nothing is released untested. When unsure, the answer is no. Needs bash, git (with the whole
# history) and gh with a token that may read Actions.
#
#   scripts/ci-proof.sh same-files WORKFLOW
#       After a merge: did a pull request run of WORKFLOW pass with exactly these files?
#       Writes tested=true|false to GITHUB_OUTPUT. Reads BEFORE, what main was before the push.
#   scripts/ci-proof.sh release WORKFLOW PATH...
#       Before a release: passes when a run of WORKFLOW passed for a commit in which PATH... are the
#       same as here. Waits for a run that is still going. PATH... are the paths WORKFLOW tests.
#
# A passed run of main counts as proof although its tests may have been skipped: the only reason
# to skip them there is the answer of same-files. Tested by scripts/ci-proof-test.sh.
set -euo pipefail

runs() { gh api "repos/$GITHUB_REPOSITORY/actions/workflows/$1/runs?$2" --jq "$3"; }

same_files() { # WORKFLOW
  local tree head
  [ "$GITHUB_EVENT_NAME" = push ] || return 1
  [[ "${BEFORE:-}" =~ ^[0-9a-f]{40}$ ]] || return 1
  tree="$(git rev-parse 'HEAD^{tree}')" || return 1
  head="$(runs "$1" "event=pull_request&status=success&per_page=30" \
    "[.workflow_runs[] | select(.head_commit.tree_id == \"$tree\") | .head_sha] | first // empty")" || return 1
  # Only a commit is a yes: on an error gh prints GitHub's answer here too.
  [[ "$head" =~ ^[0-9a-f]{40}$ ]] || return 1
  # The run tested the pull request merged into main. Those are these files only if the pull
  # request already held all of main.
  case "$(gh api "repos/$GITHUB_REPOSITORY/compare/$BEFORE...$head" --jq .status || true)" in
    ahead | identical) echo "The pull request run of $head passed with the same files." ;;
    *) return 1 ;;
  esac
}

release_state() { # WORKFLOW PATH...: prints passed, running, failed or none
  local workflow="$1" answer sha status conclusion state=none
  shift
  # Not the weekly run, which only checks dependencies, and no pull request run (see same_files).
  if ! answer="$(runs "$workflow" "per_page=100" '.workflow_runs[]
    | select((.event == "push" and .head_branch == "main") or .event == "workflow_dispatch")
    | "\(.head_sha) \(.status) \(.conclusion)"')"; then
    echo running # no answer: ask again
    return
  fi
  while read -r sha status conclusion; do
    [[ "$sha" =~ ^[0-9a-f]{40}$ ]] || continue
    git diff --quiet "$sha" HEAD -- "$@" 2>/dev/null || continue
    if [ "$status" != completed ]; then
      state=running
    elif [ "$conclusion" = success ]; then
      echo passed
      return
    elif [ "$state" = none ]; then
      state=failed
    fi
  done <<<"$answer"
  echo "$state"
}

case "${1:-}" in
  same-files)
    if same_files "$2"; then tested=true; else tested=false; fi
    echo "tested=$tested" | tee -a "$GITHUB_OUTPUT"
    ;;
  release)
    shift
    none=0
    for _ in $(seq 120); do
      state="$(release_state "$@")"
      case "$state" in
        passed)
          echo "$1 passed with these files."
          exit 0
          ;;
        failed)
          echo "::error::$1 failed or was cancelled for these files. Fix it or run it again, then run this release again."
          exit 1
          ;;
        # A run needs a moment to appear when main and the tag are pushed together.
        none) none=$((none + 1)) ;;
      esac
      if [ "$none" -ge 6 ]; then
        echo "::error::$1 never ran with these files. Start it by hand on main, then run this release again."
        exit 1
      fi
      echo "$1: $state, asking again in 30 s"
      sleep "${WAIT:-30}"
    done
    echo "::error::$1 did not finish in an hour."
    exit 1
    ;;
  *)
    sed -n '2,/^set /p' "$0" | sed '$d'
    exit 2
    ;;
esac
