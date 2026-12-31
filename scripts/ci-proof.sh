#!/usr/bin/env bash
# Finds out whether GitHub has already tested these files, so that nothing is tested twice and
# nothing is released untested. When unsure, the answer is no. Needs bash, git (with the whole
# history) and gh with a token that may read Actions.
#
#   scripts/ci-proof.sh same-files WORKFLOW
#       After a merge: did a pull request run of WORKFLOW pass with the same files? Other files
#       (website, texts) may differ. Writes tested=true|false to GITHUB_OUTPUT. Reads BEFORE, what
#       main was before the push.
#   scripts/ci-proof.sh release WORKFLOW
#       Before a release: passes when a run of WORKFLOW passed for a commit with the same files as
#       here. Waits for a run that is still going.
#   scripts/ci-proof.sh paths WORKFLOW
#       Prints which files count, as git pathspecs: the list "paths: &code" in WORKFLOW, which also
#       starts it. There is no second list. Everything the tests read must be in it.
#
# A passed run of main counts as proof although its tests may have been skipped: the only reason
# to skip them there is the answer of same-files. Tested by scripts/ci-proof-test.sh.
set -euo pipefail

runs() { gh api "repos/$GITHUB_REPOSITORY/actions/workflows/$1/runs?$2" --jq "$3"; }

PATHS=()
read_paths() { # WORKFLOW: fills PATHS, fails on anything it does not understand
  local line inside="" excluded=""
  local item="^ *- '(!?)([A-Za-z0-9._/*-]+)'\$"
  PATHS=()
  while IFS= read -r line; do
    if [ -z "$inside" ]; then
      [[ "$line" =~ ^\ *paths:\ \&code$ ]] && inside=1
    elif [[ "$line" =~ $item ]]; then
      if [ -n "${BASH_REMATCH[1]}" ]; then
        excluded=1
        PATHS+=(":(top,exclude,glob)${BASH_REMATCH[2]}")
      else
        # For GitHub the last match counts, for git an exclusion always wins.
        [ -z "$excluded" ] || { echo "$1: exclusions must come last in paths" >&2; return 1; }
        PATHS+=(":(top,glob)${BASH_REMATCH[2]}")
      fi
    elif [[ "$line" =~ ^\ *(-.*)$ ]]; then
      echo "$1: cannot read this path: $line" >&2
      return 1
    elif ! [[ "$line" =~ ^\ *(#.*)?$ ]]; then
      break
    fi
  done <"$(git rev-parse --show-toplevel)/.github/workflows/$1" || return 1
  [[ "${PATHS[0]:-}" == ":(top,glob)"* ]] || { echo "$1: no list \"paths: &code\"" >&2; return 1; }
}

same_files() { # WORKFLOW
  local answer head run touched
  [ "$GITHUB_EVENT_NAME" = push ] || return 1
  [[ "${BEFORE:-}" =~ ^[0-9a-f]{40}$ ]] || return 1
  [[ "${GITHUB_RUN_NUMBER:-}" =~ ^[0-9]+$ ]] || return 1
  read_paths "$1" || return 1
  # Only runs from before this push: a later one was tested together with a later main.
  answer="$(runs "$1" "event=pull_request&status=success&per_page=30" \
    ".workflow_runs[] | select(.run_number < $GITHUB_RUN_NUMBER) | \"\(.head_sha) \(.id)\"")" || return 1
  while read -r head run; do
    # On an error gh prints GitHub's answer here too.
    [[ "$head $run" =~ ^[0-9a-f]{40}\ [0-9]+$ ]] || continue
    # The branch may be deleted; GitHub still hands out the commit of a pull request.
    git cat-file -e "$head^{commit}" 2>/dev/null || git fetch -q --no-tags origin "$head" || continue
    git diff --quiet "$head" HEAD -- "${PATHS[@]}" || continue
    # The run tested the pull request merged into main. Those are these files only if no commit
    # that main had and the pull request had not touched them, also not one taken back later.
    touched="$(git rev-list --full-history "$head..$BEFORE" -- "${PATHS[@]}")" || continue
    [ -z "$touched" ] || continue
    # Every job really ran: a skipped one is no proof.
    [ "$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/jobs?per_page=100" \
      --jq '[.jobs[].conclusion] | length > 1 and all(. == "success")')" = true ] || continue
    echo "The pull request run $run of $head passed with the same files."
    return 0
  done <<<"$answer"
  return 1
}

release_state() { # WORKFLOW: prints passed, running, failed or none
  local answer sha status conclusion state=none
  # Not the weekly run, which only checks dependencies, and no pull request run (see same_files).
  if ! answer="$(runs "$1" "per_page=100" '.workflow_runs[]
    | select((.event == "push" and .head_branch == "main") or .event == "workflow_dispatch")
    | "\(.head_sha) \(.status) \(.conclusion)"')"; then
    echo running # no answer: ask again
    return
  fi
  while read -r sha status conclusion; do
    [[ "$sha" =~ ^[0-9a-f]{40}$ ]] || continue
    git diff --quiet "$sha" HEAD -- "${PATHS[@]}" 2>/dev/null || continue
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
  paths)
    read_paths "$2"
    printf '%s\n' "${PATHS[@]}"
    ;;
  release)
    shift
    read_paths "$1"
    none=0
    for _ in $(seq 120); do
      state="$(release_state "$1")"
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
