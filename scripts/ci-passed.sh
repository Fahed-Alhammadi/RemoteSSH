#!/usr/bin/env bash
# Puts one answer on the last commit of a pull request, the status "CI passed", which main asks for before a merge.
#
#   scripts/ci-passed.sh COMMIT
#       success: every workflow that the pull request started passed (or was skipped as a whole).
#       pending: one still runs, or the app's tests have to start and are not there yet.
#       failure: one failed or was cancelled.
# When GitHub does not answer, it ends with an error and gives no status, so nothing is merged. Needs bash, git (with the
# whole history of main) and gh with a token that may read Actions and write statuses. Used by
# .github/workflows/ci-passed.yml, tested by scripts/ci-passed-test.sh.
set -euo pipefail

commit=$1
[[ "$commit" =~ ^[0-9a-f]{40}$ ]] || { echo "not a commit: $commit" >&2; exit 2; }
cd "$(git rev-parse --show-toplevel)"

# The newest run of each workflow, as "file status conclusion". pull-request.yml is only the signal.
runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs?head_sha=$commit&event=pull_request&per_page=100" --jq '
  [.workflow_runs[] | select(.path | endswith("/pull-request.yml") | not)] | group_by(.path)[] | max_by(.run_number)
  | "\(.path | split("/") | last) \(.status) \(.conclusion)"')"

state=success
say() { # STATE: failure wins over pending, pending over success
  if [ "$1" = failure ] || [ "$state" = success ]; then state=$1; fi
}
tests=""
while read -r file status conclusion; do
  [ -n "$file" ] || continue
  echo "$file: $status $conclusion"
  [ "$file" != desktop.yml ] || tests=1
  case "$status $conclusion" in
    "completed success" | "completed skipped") ;;
    "completed "*) say failure ;;
    *) say pending ;;
  esac
done <<<"$runs"

# GitHub starts the workflows one after the other. Without this a change of the app could look like one of only texts for
# a moment, and would be merged untested.
if [ -z "$tests" ]; then
  git cat-file -e "$commit^{commit}" 2>/dev/null || git fetch -q --no-tags origin "$commit"
  list="$(bash scripts/ci-proof.sh paths desktop.yml)"
  paths=()
  while IFS= read -r line; do paths+=("$line"); done <<<"$list"
  changed="$(git diff --name-only "HEAD...$commit" -- "${paths[@]}")"
  if [ -n "$changed" ]; then
    echo "The tests of the app have not started yet, needed for:" "$changed"
    say pending
  fi
fi

case "$state" in
  success) text="Everything this change started has passed" ;;
  pending) text="Checks are still running" ;;
  failure) text="A check failed or was cancelled" ;;
esac
gh api -X POST "repos/$GITHUB_REPOSITORY/statuses/$commit" -f state="$state" -f context="CI passed" \
  -f description="$text" -f target_url="${GITHUB_SERVER_URL:-https://github.com}/$GITHUB_REPOSITORY/commit/$commit/checks" >/dev/null
echo "$state: $text"
