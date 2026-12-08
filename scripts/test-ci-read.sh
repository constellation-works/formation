#!/usr/bin/env bash
# Exercise the CI reader with a local gh stand-in, including both rollup types.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$root/.orbit/tmp"
scratch=$(mktemp -d "$root/.orbit/tmp/ci-read-test.XXXXXXXX")
cat > "$scratch/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
case "$1 $2" in
  'run list') printf '%s\n' "$CI_READ_RUNS" ;;
  'api repos/example/repo/actions/workflows?per_page=100') printf '%s\n' "$CI_READ_WORKFLOWS" ;;
  'pr list') printf '%s\n' "$CI_READ_FIXTURE" ;;
  *) echo "unexpected gh invocation: $*" >&2; exit 1 ;;
esac
GH
chmod +x "$scratch/gh"
export PATH="$scratch:$PATH"
export CI_READ_FIXTURE CI_READ_RUNS CI_READ_WORKFLOWS
CI_READ_RUNS='[]'
CI_READ_WORKFLOWS='{"total_count":0,"workflows":[]}'
CI_READ_FIXTURE=$(jq -cn '
  (now - 120 | todateiso8601) as $recent
  | (now - 1200 | todateiso8601) as $old
  | [{number: 1, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
      statusCheckRollup: [
        {context: "recent-status", state: "FAILURE", createdAt: $recent},
        {context: "old-status", state: "ERROR", createdAt: $old},
        {name: "recent-check", conclusion: "FAILURE", completedAt: $recent},
        {name: "old-check", conclusion: "TIMED_OUT", completedAt: $old},
        {name: "successful-check", conclusion: "SUCCESS", completedAt: $old}
      ]}]')

reader="$root/plugin/skills/formation/scripts/ci-read.sh"
default_output=$(bash "$reader" example/repo main)
expected=$'pr:1:abcdef012\tci_red | medium | PR #1 | old-check, old-status failed at abcdef012 | gh pr checks 1 -R example/repo'
if [[ "$default_output" != "$expected" ]]; then
  printf 'default grace: expected %q, got %q\n' "$expected" "$default_output" >&2
  exit 1
fi
short_output=$(bash "$reader" example/repo main 1)
expected=$'pr:1:abcdef012\tci_red | medium | PR #1 | old-check, old-status, recent-check, recent-status failed at abcdef012 | gh pr checks 1 -R example/repo'
if [[ "$short_output" != "$expected" ]]; then
  printf 'one-minute grace: expected %q, got %q\n' "$expected" "$short_output" >&2
  exit 1
fi
# Base branch: a deleted or disabled workflow's red run is not read; an active one's is.
CI_READ_FIXTURE='[]'
CI_READ_WORKFLOWS='{"total_count":2,"workflows":[{"id":1,"name":"ci","state":"active"},{"id":3,"name":"old","state":"disabled_manually"}]}'
CI_READ_RUNS='[
  {"databaseId":10,"workflowDatabaseId":1,"workflowName":"ci","status":"completed","conclusion":"failure","headSha":"0123456789ab"},
  {"databaseId":11,"workflowDatabaseId":2,"workflowName":"template","status":"completed","conclusion":"failure","headSha":"0123456789ab"},
  {"databaseId":12,"workflowDatabaseId":3,"workflowName":"old","status":"completed","conclusion":"failure","headSha":"0123456789ab"}]'
base_output=$(bash "$reader" --base-only example/repo main)
expected=$'ci:ci:012345678\tci_red | high | run 10 | ci failure on main at 012345678 | gh run view 10 -R example/repo --log-failed'
if [[ "$base_output" != "$expected" ]]; then
  printf 'inactive workflows: expected %q, got %q\n' "$expected" "$base_output" >&2
  exit 1
fi
CI_READ_WORKFLOWS='{"total_count":101,"workflows":[{"id":1,"name":"ci","state":"active"}]}'
if bash "$reader" --base-only example/repo main >/dev/null 2>&1; then
  printf '%s\n' 'a truncated workflow list must fail the read' >&2
  exit 1
fi
printf '%s\n' 'ci-read grace and active-workflow regressions passed'
