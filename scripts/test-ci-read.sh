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
  'run list') printf '%s\n' '[]' ;;
  'pr list') printf '%s\n' "$CI_READ_FIXTURE" ;;
  *) echo "unexpected gh invocation: $*" >&2; exit 1 ;;
esac
GH
chmod +x "$scratch/gh"
export PATH="$scratch:$PATH"
export CI_READ_FIXTURE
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
printf '%s\n' 'ci-read grace regression passed'
