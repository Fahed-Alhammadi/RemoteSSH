#!/usr/bin/env bash
# Tests scripts/ci-passed.sh, which decides whether a pull request may be merged. Needs bash, git and jq; GitHub's answers
# are faked.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/bin" "$WORK/repo/scripts" "$WORK/repo/.github/workflows"
# The fake gh: RUNS is GitHub's JSON, which the script's own filter goes through; "error" is a failed call.
cat >"$WORK/bin/gh" <<'FAKE'
#!/usr/bin/env bash
case "$*" in
  "api repos/o/r/actions/runs?head_sha=$COMMIT&event=pull_request&per_page=100 --jq "*)
    if [ "$RUNS" = error ]; then echo '{"message":"Server Error"}'; exit 1; fi
    jq -r "$4" <<<"$RUNS" ;;
  "api -X POST repos/o/r/statuses/$COMMIT -f state="*" -f context=CI passed "*) echo "${6#state=}" >"$SAID" ;;
  *) echo "unexpected: $*" >&2; exit 2 ;;
esac
FAKE
chmod +x "$WORK/bin/gh"
export PATH="$WORK/bin:$PATH" SAID="$WORK/said" GITHUB_REPOSITORY=o/r RUNS COMMIT

cd "$WORK/repo"
cp "$HERE/ci-passed.sh" "$HERE/ci-proof.sh" scripts/
cp "$HERE/../.github/workflows/desktop.yml" .github/workflows/ # the real list of paths
g() { git -c user.name=test -c user.email=test@example.com -c commit.gpgsign=false "$@"; }
branch() { # NAME FILE: a pull request that changes FILE; main goes on with the app in the meantime
  g checkout -q -b "$1" start
  mkdir -p "$(dirname "$2")"
  echo "$1" >>"$2"
  g add -A
  g commit -qm "$1"
}
g init -q -b main .
g add -A
g commit -qm start
g tag start
branch text README.md
branch app desktop/app.ts
branch pictures desktop/e2e/shots.py # excluded from the list
g checkout -q main
mkdir -p desktop
echo later >desktop/main.ts
g add -A
g commit -qm later

failed=0
expect() { # NAME BRANCH WANT RUN...   RUN is "file number status conclusion"
  local name=$1 want=$3 got
  COMMIT="$(g rev-parse "$2")"
  shift 3
  [ "$*" = error ] && RUNS=error ||
    RUNS="$(printf '%s\n' "pull-request.yml 1 in_progress null" "$@" | jq -Rn '{workflow_runs: [inputs | split(" ")
      | {path: ".github/workflows/\(.[0])", run_number: (.[1] | tonumber), status: .[2], conclusion: (.[3] | if . == "null" then null else . end)}]}')"
  rm -f "$SAID"
  bash scripts/ci-passed.sh "$COMMIT" >"$WORK/log" 2>&1 || true
  got="$(cat "$SAID" 2>/dev/null || echo nothing)"
  if [ "$got" = "$want" ]; then echo "ok    $name"; else
    echo "FAIL  $name: want $want, got $got" >&2
    cat "$WORK/log" >&2
    failed=1
  fi
}
expect "only texts" text success
expect "only a file that needs no test" pictures success
expect "the app, its tests are not there yet" app pending
expect "the app, its tests wait" app pending "desktop.yml 1 queued null"
expect "the app, its tests run" app pending "desktop.yml 1 in_progress null"
expect "the app, its tests passed" app success "desktop.yml 1 completed success"
for c in failure cancelled timed_out action_required startup_failure; do
  expect "the app, its tests ended with $c" app failure "desktop.yml 1 completed $c"
done
expect "a workflow that was skipped" app success "desktop.yml 1 completed success" "codeql.yml 1 completed skipped"
expect "one passed, one runs" app pending "desktop.yml 1 completed success" "codeql.yml 1 in_progress null"
expect "one failed, one runs" app failure "codeql.yml 1 in_progress null" "desktop.yml 1 completed failure"
expect "one failed, a later one runs" app failure "codeql.yml 1 completed failure" "desktop.yml 1 in_progress null"
expect "only CodeQL, while the app's tests are missing" app pending "codeql.yml 1 completed success"
expect "the newest run counts, passed" app success "desktop.yml 2 completed success" "desktop.yml 1 completed cancelled"
expect "the newest run counts, running" app pending "desktop.yml 9 completed success" "desktop.yml 10 in_progress null"
expect "no answer from GitHub" text nothing error

# Nothing may look green because the list of paths cannot be read.
sed -i.bak 's/paths: &code/paths: \&other/' .github/workflows/desktop.yml
expect "the list of paths cannot be read" app nothing

# Every workflow that a pull request can start is one that ci-passed.yml listens to.
cd "$HERE/../.github/workflows"
heard="$(sed -n 's/^    workflows: \[\(.*\)\]$/, \1,/p' ci-passed.yml)"
for file in *.yml; do
  grep -qE '^  pull_request:' "$file" || continue
  name="$(sed -n 's/^name: //p' "$file")"
  if [[ "$heard" == *", $name,"* ]]; then echo "ok    ci-passed.yml listens to $name"; else
    echo "FAIL  ci-passed.yml does not listen to $name ($file)" >&2
    failed=1
  fi
done

[ "$failed" = 0 ] || { echo "ci-passed test failed" >&2; exit 1; }
echo "ci-passed test passed"
