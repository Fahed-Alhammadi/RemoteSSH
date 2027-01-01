#!/usr/bin/env bash
# Tests scripts/ci-proof.sh, which decides whether tests are skipped and whether a release may go
# out: a mistake there would go unseen. Needs bash and git; GitHub's answers are faked.
set -euo pipefail

PROOF="$(cd "$(dirname "$0")" && pwd)/ci-proof.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
failed=0
expect() { # NAME WANT GOT
  if [ "$2" = "$3" ]; then echo "ok    $1"; else
    echo "FAIL  $1: want $2, got $3" >&2
    failed=1
  fi
}

# The list in the real workflow can be read. If not, nothing would be skipped and nobody would see why.
(cd "$(dirname "$PROOF")" && bash "$PROOF" paths desktop.yml)

mkdir "$WORK/bin" "$WORK/repo"
# The fake gh. FAKE_PR and FAKE_JOBS are GitHub's JSON, which the script's own filter goes through;
# FAKE_RUNS is a filtered answer; "error" is a failed call.
# FAKE_LATER, when set, is the answer about the runs from the second question on.
cat >"$WORK/bin/gh" <<'FAKE'
#!/usr/bin/env bash
filter=.
case "$2" in
  "repos/o/r/actions/workflows/t.yml/runs?event=pull_request&status=success"*) answer="$FAKE_PR" filter="$4" ;;
  "repos/o/r/actions/runs/77/jobs?"*) answer="$FAKE_JOBS" filter="$4" ;;
  *"/t.yml/runs?per_page="*)
    answer="$FAKE_RUNS" filter=""
    if [ -n "${FAKE_LATER:-}" ] && [ -e "$ASKED" ]; then answer="$FAKE_LATER"; fi
    touch "$ASKED" ;;
  *) echo "unexpected: $*" >&2; exit 2 ;;
esac
if [ "$answer" = error ]; then echo '{"message":"Server Error"}'; exit 1; fi
if [ -n "$filter" ]; then jq -r "$filter" <<<"$answer"; else printf '%s\n' "$answer"; fi
FAKE
chmod +x "$WORK/bin/gh"
export PATH="$WORK/bin:$PATH" ASKED="$WORK/asked" GITHUB_REPOSITORY=o/r GITHUB_OUTPUT="$WORK/out" WAIT=0
export FAKE_PR="" FAKE_JOBS="" FAKE_RUNS="" FAKE_LATER="" GITHUB_EVENT_NAME=push GITHUB_RUN_NUMBER=10 BEFORE=""

cd "$WORK/repo"
g() { git -c user.name=test -c user.email=test@example.com -c commit.gpgsign=false "$@"; }
g init -q -b main .
commit() { # FILE
  mkdir -p "$(dirname "$1")"
  echo "$RANDOM $RANDOM" >>"$1"
  g add -A
  g commit -qm "$1"
  g rev-parse HEAD
}
mkdir -p .github/workflows
workflow() { printf '%s\n' "on:" "  push:" "    paths: &code" "$@" "  pull_request:" "    paths: *code" >.github/workflows/t.yml; }
workflow "      - 'app/**'" "      # A remark." "      - '!app/pictures/**'"
A="$(commit app/a.rs)"
B="$(commit app/a.rs)"
C="$(commit CHANGELOG.md)"
OTHER=0123456789012345678901234567890123456789

same() { # NAME WANT
  : >"$GITHUB_OUTPUT"
  bash "$PROOF" same-files t.yml >"$WORK/log" 2>&1 || true
  expect "$1" "tested=$2" "$(cat "$GITHUB_OUTPUT")"
}
passed() { FAKE_PR="{\"workflow_runs\":[{\"run_number\":${2:-9},\"id\":77,\"head_sha\":\"$1\"}]}"; }
# A pull request that changes app/a.rs, branched off at C. Then main gains one commit per FILE
# ("undo" takes the last one back), and the pull request is squashed into it.
merged() { # FILE...
  g checkout -q -B pr "$C"
  PR="$(commit app/a.rs)"
  passed "$PR"
  g checkout -q -B main "$C"
  local file
  for file in "$@"; do
    if [ "$file" = undo ]; then g revert --no-edit HEAD >/dev/null; else commit "$file" >/dev/null; fi
  done
  BEFORE="$(g rev-parse HEAD)"
  g merge -q --squash pr >/dev/null 2>&1
  g commit -qm "pull request"
}
JOBS='{"jobs":[{"conclusion":"success"},{"conclusion":"success"}]}'
FAKE_JOBS="$JOBS"
merged
same "the pull request held all of main" true
merged Website/index.html README.md
same "only other files changed in between" true
merged app/pictures/a.png
same "only an excluded file changed in between" true
merged app/b.rs
same "a product file changed in between" false
merged app/b.rs undo
same "a product file changed in between and was taken back" false
merged .github/workflows/t.yml Website/index.html
same "a file that is not in the list" true
g checkout -q main
commit app/a.rs >/dev/null
same "other product files than the pull request had" false

merged Website/index.html
passed "$OTHER"
same "a commit that cannot be found" false
# The branch is deleted and the commit is only on GitHub.
g clone -q --no-local --single-branch --branch main . "$WORK/clone"
g update-ref refs/pull/1/head "$PR"
g branch -qD pr
passed "$PR"
cd "$WORK/clone"
if git cat-file -e "$PR" 2>/dev/null; then echo "FAIL  the clone must not have the commit" >&2; failed=1; fi
same "a commit that must be fetched" true
cd "$WORK/repo"

for FAKE_JOBS in '{"jobs":[{"conclusion":"success"},{"conclusion":"skipped"}]}' '{"jobs":[{"conclusion":"success"}]}' \
  '{"jobs":[]}' '{"message":"Not Found"}' error; do same "not when its tests did not run: $FAKE_JOBS" false; done
FAKE_JOBS="$JOBS"
passed "$PR" 11
same "not for a pull request run after this push" false
for FAKE_PR in '{"workflow_runs":[]}' '{"message":"Not Found"}' error; do same "no run: $FAKE_PR" false; done
passed "$PR"
for GITHUB_EVENT_NAME in pull_request workflow_dispatch schedule; do same "never for $GITHUB_EVENT_NAME" false; done
GITHUB_EVENT_NAME=push
before=$BEFORE
for BEFORE in "" 0000000000000000000000000000000000000000 "$OTHER"; do same "not without knowing what main was before ($BEFORE)" false; done
BEFORE=$before
same "still yes after all of these" true

# A list that cannot be read is no yes.
workflow "      - app/**"
same "a path without quotes" false
workflow "      - '!app/pictures/**'" "      - 'app/**'"
same "an exclusion that does not come last" false
workflow "      - '!app/pictures/**'"
same "only exclusions" false
workflow
same "no paths" false
rm .github/workflows/t.yml
same "no workflow" false
g checkout -qf --detach "$C"

release() { # NAME WANT
  local got=refused
  rm -f "$ASKED"
  if bash "$PROOF" release t.yml >"$WORK/log" 2>&1; then got=released; fi
  expect "$1" "$2" "$got"
}
FAKE_RUNS="$C completed success"
release "this commit passed" released
FAKE_RUNS="$B completed success"
release "only a text changed since the commit that passed" released
FAKE_RUNS="$A completed success"
release "the app changed since the commit that passed" refused
FAKE_RUNS="$OTHER completed success"
release "a commit that is not here" refused
FAKE_RUNS=""
release "no run" refused
FAKE_RUNS="$B completed failure"$'\n'"$A completed success"
release "the run of these files failed" refused
FAKE_RUNS="$B completed cancelled"
release "the run of these files was cancelled" refused
FAKE_RUNS="$B completed failure"$'\n'"$B completed success"
release "it passed in another run of the same files" released
FAKE_RUNS="$B in_progress null"
FAKE_LATER="$B completed success"
release "waits for a run that then passes" released
FAKE_LATER="$B completed failure"
release "waits for a run that then fails" refused
FAKE_RUNS=error FAKE_LATER="$B completed success"
release "asks again when GitHub gives no answer" released
FAKE_RUNS=error FAKE_LATER=error
release "never without an answer" refused

FAKE_RUNS="$B completed success" FAKE_LATER=""
workflow
release "never without a list of paths" refused

[ "$failed" = 0 ] || { echo "ci-proof test failed" >&2; exit 1; }
echo "ci-proof test passed"

exit 1 # broken on purpose, never merged
