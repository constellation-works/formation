#!/usr/bin/env bash
# Exercise scripts/verify-release-ci.sh with a local gh stand-in: only a completed push or
# dispatch run whose head SHA is the release commit, with both native jobs green, passes.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$root/.orbit/tmp"
scratch=$(mktemp -d "$root/.orbit/tmp/verify-release-ci-test.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
cat > "$scratch/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
case "$1 $2" in
  'run list') printf '%s\n' "$VERIFY_RUNS" ;;
  'run view') jq -c --argjson id "$3" '.[$id | tostring]' "$VERIFY_VIEWS" ;;
  *) echo "unexpected gh invocation: $*" >&2; exit 1 ;;
esac
GH
chmod +x "$scratch/gh"
export PATH="$scratch:$PATH"
VERIFY_VIEWS="$scratch/views.json"
export VERIFY_RUNS VERIFY_VIEWS

prep=$(printf 'a%.0s' $(seq 40))
newer=$(printf 'b%.0s' $(seq 40))
view() { # head sha, status, linux conclusion, macos conclusion
  jq -cn --arg sha "$1" --arg status "$2" --arg linux "$3" --arg macos "$4" \
    '{event: "push", headSha: $sha, status: $status, jobs: [
       {name: "changes", conclusion: "success"},
       {name: "ci (ubuntu-latest)", conclusion: $linux},
       {name: "ci (macos-latest)", conclusion: $macos}]}'
}

failed=0
# (label, expected exit, runs listed for the commit, run views by id)
check() {
  local label=$1 want=$2 runs=$3 views=$4 got=0
  VERIFY_RUNS=$runs
  printf '%s\n' "$views" > "$VERIFY_VIEWS"
  "$root/scripts/verify-release-ci.sh" "$prep" >/dev/null 2>&1 || got=$?
  if [ "$got" != "$want" ]; then
    echo "FAIL $label: expected exit $want, got $got" >&2
    failed=1
  fi
}
run() { jq -cn --argjson id "$1" --arg event "$2" --arg sha "$3" '{databaseId: $id, event: $event, headSha: $sha}'; }

ok=$(view "$prep" completed success success)
check "push run, both jobs green" 0 "[$(run 1 push "$prep")]" "{\"1\": $ok}"
check "macOS coalesced away: push run has a cancelled macOS job" 1 \
  "[$(run 1 push "$prep")]" "{\"1\": $(view "$prep" completed success cancelled)}"
check "no run at all for the commit" 1 "[]" "{}"
check "recovery: cancelled push run, then a green dispatch run" 0 \
  "[$(run 2 workflow_dispatch "$prep"),$(run 1 push "$prep")]" \
  "{\"1\": $(view "$prep" completed success cancelled), \"2\": $ok}"
check "run still in progress" 1 "[$(run 3 workflow_dispatch "$prep")]" \
  "{\"3\": $(view "$prep" in_progress success '')}"
check "dispatch ran on a newer head, not the commit" 1 "[$(run 4 workflow_dispatch "$newer")]" "{\"4\": $(view "$newer" completed success success)}"
check "a pull request run does not count" 1 "[$(run 5 pull_request "$prep")]" "{\"5\": $ok}"
check "skipped macOS job does not count" 1 "[$(run 6 push "$prep")]" \
  "{\"6\": $(view "$prep" completed success skipped)}"

status=0
"$root/scripts/verify-release-ci.sh" abc >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || { echo "FAIL short SHA: expected exit 2, got $status" >&2; failed=1; }
status=0
"$root/scripts/verify-release-ci.sh" >/dev/null 2>&1 || status=$?
[ "$status" = 2 ] || { echo "FAIL no argument: expected exit 2, got $status" >&2; failed=1; }

[ "$failed" = 0 ] || exit 1
echo "verify-release-ci: 10 cases passed"
