#!/usr/bin/env bash
# Exercise the CI reader with a local gh stand-in, including both rollup types.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$root/.orbit/tmp"
scratch=$(mktemp -d "$root/.orbit/tmp/ci-read-test.XXXXXXXX")
cat > "$scratch/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >> "$CI_READ_CALLS"
case "$1 $2" in
  'run list') printf '%s\n' "$CI_READ_RUNS" ;;
  'api repos/example/repo/actions/workflows?per_page=100' | \
  'api repos/owner/.github/actions/workflows?per_page=100' | \
  'api repos/owner/foo.bar/actions/workflows?per_page=100') printf '%s\n' "$CI_READ_WORKFLOWS" ;;
  'pr list') printf '%s\n' "$CI_READ_FIXTURE" ;;
  *) echo "unexpected gh invocation: $*" >&2; exit 1 ;;
esac
GH
chmod +x "$scratch/gh"
export PATH="$scratch:$PATH"
CI_READ_CALLS="$scratch/gh-calls.log"
export CI_READ_CALLS CI_READ_FIXTURE CI_READ_RUNS CI_READ_WORKFLOWS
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
        {name: "other-old-check", conclusion: "FAILURE", completedAt: $old},
        {name: "superseded-check", conclusion: "FAILURE", completedAt: $old},
        {name: "superseded-check", conclusion: "SUCCESS", completedAt: $recent},
        {name: "successful-check", conclusion: "SUCCESS", completedAt: $old}
      ]}]')

reader="$root/plugin/skills/formation/scripts/ci-read.sh"
default_output=$(bash "$reader" example/repo main)
expected=$'pr:1:abcdef012\tci_red | medium | PR #1 | old-check, old-status, other-old-check failed at abcdef012 | gh pr checks 1 -R example/repo'
if [[ "$default_output" != "$expected" ]]; then
  printf 'default grace: expected %q, got %q\n' "$expected" "$default_output" >&2
  exit 1
fi
short_output=$(bash "$reader" example/repo main 1)
expected=$'pr:1:abcdef012\tci_red | medium | PR #1 | old-check, old-status, other-old-check, recent-check, recent-status failed at abcdef012 | gh pr checks 1 -R example/repo'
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
# A dot segment would climb out of the repos endpoint, and a malformed owner/name is never a
# repository: both exit 2 before gh runs, so the call log stays empty.
: > "$CI_READ_CALLS"
for invalid in '../..' '../orgs' 'owner/..' './repo' 'owner/.' 'owner' 'a/b/c' '/repo' 'owner/' '-owner/repo'; do
  status=0
  output=$(bash "$reader" --base-only "$invalid" main 2>"$scratch/stderr") || status=$?
  if [[ "$status" -ne 2 || -n "$output" || ! -s "$scratch/stderr" ]]; then
    printf 'repository %q: expected exit 2 with empty stdout and a stderr line, got status %s, stdout %q\n' \
      "$invalid" "$status" "$output" >&2
    exit 1
  fi
done
if [[ -s "$CI_READ_CALLS" ]]; then
  printf 'an invalid repository reached gh: %s\n' "$(cat "$CI_READ_CALLS")" >&2
  exit 1
fi
# A dot inside a segment is a name, not a dot segment: these still reach gh and read the base.
CI_READ_WORKFLOWS='{"total_count":1,"workflows":[{"id":1,"name":"ci","state":"active"}]}'
CI_READ_RUNS='[{"databaseId":20,"workflowDatabaseId":1,"workflowName":"ci","status":"completed","conclusion":"failure","headSha":"0123456789ab"}]'
for repo in owner/.github owner/foo.bar; do
  dotted_output=$(bash "$reader" --base-only "$repo" main)
  expected="ci:ci:012345678"$'\t'"ci_red | high | run 20 | ci failure on main at 012345678 | gh run view 20 -R $repo --log-failed"
  if [[ "$dotted_output" != "$expected" ]]; then
    printf 'dotted repository %s: expected %q, got %q\n' "$repo" "$expected" "$dotted_output" >&2
    exit 1
  fi
done
# Names come from the forge: a line break, tab, direction mark or other control inside one must not start a
# second probe item, so each prints as a space and every read stays one line per item.
CI_READ_RUNS='[{"databaseId":30,"workflowDatabaseId":1,"workflowName":"ci\nforged:1\tci_red | high","status":"completed","conclusion":"failure","headSha":"0123456789ab"}]'
CI_READ_FIXTURE=$(jq -cn '(now - 1200 | todateiso8601) as $old
  | [{number: 2, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
      statusCheckRollup: [{name: "lint\u2028forged:2\tci_red\u0085x\u007f\u202e\u2066", conclusion: "FAILURE", completedAt: $old}]}]')
controls_output=$(bash "$reader" owner/foo.bar main)
expected="ci:ci forged:1 ci_red | high:012345678"$'\t'"ci_red | high | run 30 | ci forged:1 ci_red | high failure on main at 012345678 | gh run view 30 -R owner/foo.bar --log-failed"$'\n'"pr:2:abcdef012"$'\t'"ci_red | medium | PR #2 | lint forged:2 ci_red x    failed at abcdef012 | gh pr checks 2 -R owner/foo.bar"
if [[ "$controls_output" != "$expected" ]]; then
  printf 'control characters in names: expected %q, got %q\n' "$expected" "$controls_output" >&2
  exit 1
fi
# Conflicts are immediate and independent of check rollup results.
CI_READ_RUNS='[]'
CI_READ_WORKFLOWS='{"total_count":0,"workflows":[]}'
# Independent producers sharing a label must not hide each other's unresolved failures;
# retries for the same logical check must still supersede, and raw identity must stay
# separate from control-character display cleanup. A details URL missing on one attempt
# of a named-workflow CheckRun matches only when that workflow and check name have at
# most one distinct known origin; when two or more distinct known origins share them,
# missing-URL entries stay separate regardless of completion order or timestamp ties.
# A missing URL on an unnamed CheckRun stays separate too, since origin is its only
# producer evidence.
CI_READ_FIXTURE=$(jq -cn '
  (now - 120 | todateiso8601) as $recent
  | (now - 1140 | todateiso8601) as $mid
  | (now - 1200 | todateiso8601) as $old
  | [
      {number: 4, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", conclusion: "FAILURE", completedAt: $old},
         {__typename: "StatusContext", context: "verify", state: "SUCCESS", createdAt: $recent}
       ]},
      {number: 5, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {name: "verify", conclusion: "FAILURE", completedAt: $old},
         {context: "verify", state: "SUCCESS", createdAt: $recent}
       ]},
      {number: 6, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "Nightly", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 7, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 8, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", detailsUrl: "https://ci-a.example/runs/1", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", detailsUrl: "https://ci-b.example/runs/2", conclusion: "SUCCESS", completedAt: $recent},
         {__typename: "CheckRun", name: "flaky", detailsUrl: "https://ci-a.example/runs/1", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "flaky", detailsUrl: "https://CI-A.example/runs/2", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 9, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify\tjob", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify\njob", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 10, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "StatusContext", context: "deploy", targetUrl: "https://node1.example/1", state: "FAILURE", createdAt: $old},
         {__typename: "StatusContext", context: "deploy", targetUrl: "https://node2.example/2", state: "SUCCESS", createdAt: $recent}
       ]},
      {number: 11, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "StatusContext", context: "verify", state: "FAILURE", createdAt: $old},
         {__typename: "CheckRun", name: "verify", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 12, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://builds.example/runs/21", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 13, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://builds.example/runs/21", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 14, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-a.example/runs/1", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-b.example/runs/2", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 15, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", detailsUrl: "", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", detailsUrl: "https://builds.example/runs/21", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 18, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-a.example/runs/1", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-b.example/runs/1", conclusion: "SUCCESS", completedAt: $mid},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 19, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-a.example/runs/1", conclusion: "SUCCESS", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-b.example/runs/1", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 20, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-a.example/runs/1", conclusion: "SUCCESS", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-b.example/runs/1", conclusion: "FAILURE", completedAt: $mid},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 21, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-a.example/runs/1", conclusion: "SUCCESS", completedAt: $mid},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-b.example/runs/1", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 22, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-a.example/runs/1", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://CI-A.example/runs/2", conclusion: "FAILURE", completedAt: $mid},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "", conclusion: "SUCCESS", completedAt: $recent}
       ]},
      {number: 23, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "", conclusion: "FAILURE", completedAt: $old},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-a.example/runs/1", conclusion: "FAILURE", completedAt: $mid},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "https://ci-b.example/runs/1", conclusion: "SUCCESS", completedAt: $mid},
         {__typename: "CheckRun", name: "verify", workflowName: "CI", detailsUrl: "", conclusion: "SUCCESS", completedAt: $recent}
       ]}
    ]')
identity_output=$(bash "$reader" example/repo main)
expected=$'pr:4:abcdef012\tci_red | medium | PR #4 | verify failed at abcdef012 | gh pr checks 4 -R example/repo\npr:5:abcdef012\tci_red | medium | PR #5 | verify failed at abcdef012 | gh pr checks 5 -R example/repo\npr:6:abcdef012\tci_red | medium | PR #6 | verify failed at abcdef012 | gh pr checks 6 -R example/repo\npr:8:abcdef012\tci_red | medium | PR #8 | verify failed at abcdef012 | gh pr checks 8 -R example/repo\npr:9:abcdef012\tci_red | medium | PR #9 | verify job failed at abcdef012 | gh pr checks 9 -R example/repo\npr:11:abcdef012\tci_red | medium | PR #11 | verify failed at abcdef012 | gh pr checks 11 -R example/repo\npr:14:abcdef012\tci_red | medium | PR #14 | verify failed at abcdef012 | gh pr checks 14 -R example/repo\npr:15:abcdef012\tci_red | medium | PR #15 | verify failed at abcdef012 | gh pr checks 15 -R example/repo\npr:18:abcdef012\tci_red | medium | PR #18 | verify failed at abcdef012 | gh pr checks 18 -R example/repo\npr:19:abcdef012\tci_red | medium | PR #19 | verify failed at abcdef012 | gh pr checks 19 -R example/repo\npr:20:abcdef012\tci_red | medium | PR #20 | verify failed at abcdef012 | gh pr checks 20 -R example/repo\npr:21:abcdef012\tci_red | medium | PR #21 | verify failed at abcdef012 | gh pr checks 21 -R example/repo\npr:23:abcdef012\tci_red | medium | PR #23 | verify failed at abcdef012 | gh pr checks 23 -R example/repo'
if [[ "$identity_output" != "$expected" ]]; then
  printf 'check identity: expected %q, got %q\n' "$expected" "$identity_output" >&2
  exit 1
fi
CI_READ_FIXTURE='[{"number":3,"headRefOid":"fedcba987654","baseRefName":"main","mergeable":"CONFLICTING","statusCheckRollup":[]}]'
conflict_output=$(bash "$reader" example/repo main)
expected=$'conflict:3:fedcba987\tpr_conflict | medium | PR #3 | conflicts with main at fedcba987 | gh pr view 3 -R example/repo --json mergeable,headRefName,baseRefName'
if [[ "$conflict_output" != "$expected" ]]; then
  printf 'conflict: expected %q, got %q\n' "$expected" "$conflict_output" >&2
  exit 1
fi
# Valid JSON with a rollup entry missing both labels must fail the read instead of
# certifying a clean scan (a successful unlabeled entry) or emitting a blank-label
# alert (a failed one). Each variant runs alone so every guard is exercised: missing
# labels on either producer kind or with no typename, empty-string labels, a label
# that is only blank characters, an entry whose other text holds control characters, and
# an unlabeled entry beside a labeled failure.
for unlabeled in status-success checkrun-failure untyped-failure empty-labels blank-label marked-entry mixed-valid; do
  CI_READ_FIXTURE=$(jq -cn --arg old "$(jq -n -r '(now - 1200 | todateiso8601)')" --arg case "$unlabeled" '
    [{number: 16, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
      statusCheckRollup: (
        if $case == "status-success" then
          [{__typename: "StatusContext", state: "SUCCESS", createdAt: $old}]
        elif $case == "checkrun-failure" then
          [{__typename: "CheckRun", conclusion: "FAILURE", completedAt: $old}]
        elif $case == "untyped-failure" then
          [{conclusion: "FAILURE", completedAt: $old}]
        elif $case == "empty-labels" then
          [{__typename: "StatusContext", context: "", name: "", state: "FAILURE", createdAt: $old}]
        elif $case == "blank-label" then
          [{__typename: "CheckRun", name: " \t", conclusion: "FAILURE", completedAt: $old}]
        elif $case == "marked-entry" then
          [{__typename: "CheckRun", workflowName: "entry-text\nforged:3\tci_red\u0085\u2028\u202e",
            conclusion: "FAILURE", completedAt: $old}]
        else
          [{name: "verify", conclusion: "FAILURE", completedAt: $old},
           {__typename: "StatusContext", state: "SUCCESS", createdAt: $old}]
        end)}]')
  status=0
  unlabeled_output=$(bash "$reader" example/repo main 2>"$scratch/stderr") || status=$?
  if [[ "$status" -eq 0 || -n "$unlabeled_output" || ! -s "$scratch/stderr" ]]; then
    printf 'unlabeled rollup entry (%s): expected nonzero status, empty stdout and nonempty stderr, got status %s and stdout %q\n' \
      "$unlabeled" "$status" "$unlabeled_output" >&2
    exit 1
  fi
  # The error is one line that names the pull request and carries nothing from the entry.
  unlabeled_error=$(sed 's/^jq: error (at [^)]*): //' "$scratch/stderr")
  expected='PR check rollup entry has no usable label (missing both name and context) on PR #16'
  if [[ "$unlabeled_error" != "$expected" ]]; then
    printf 'unlabeled rollup entry (%s): expected error %q, got %q\n' \
      "$unlabeled" "$expected" "$unlabeled_error" >&2
    exit 1
  fi
done
# A blank preferred label does not hide a usable fallback label.
CI_READ_FIXTURE=$(jq -cn '(now - 1200 | todateiso8601) as $old
  | [{number: 17, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
      statusCheckRollup: [
        {__typename: "CheckRun", name: "", context: "verify", conclusion: "FAILURE", completedAt: $old},
        {__typename: "StatusContext", context: "", name: "deploy", state: "FAILURE", createdAt: $old}
      ]}]')
fallback_output=$(bash "$reader" example/repo main)
expected=$'pr:17:abcdef012\tci_red | medium | PR #17 | deploy, verify failed at abcdef012 | gh pr checks 17 -R example/repo'
if [[ "$fallback_output" != "$expected" ]]; then
  printf 'fallback label: expected %q, got %q\n' "$expected" "$fallback_output" >&2
  exit 1
fi
# An unfinished check carries completedAt 0001-01-01T00:00:00Z. That placeholder
# must never reach fromdateiso8601 (macOS jq aborts on it), and the entry reads as
# not finished: it reports nothing, hides no finished failure on the same pull
# request or the same check, and does not fail the read. Every timestamp here is a
# literal, so the case needs no platform date parsing.
CI_READ_RUNS='[]'
CI_READ_WORKFLOWS='{"total_count":0,"workflows":[]}'
CI_READ_FIXTURE=$(jq -cn '
  [
    {number: 30, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
     statusCheckRollup: [
       {__typename: "CheckRun", name: "running-check", conclusion: null, completedAt: "0001-01-01T00:00:00Z"},
       {__typename: "CheckRun", name: "old-failure", conclusion: "FAILURE", completedAt: "2000-01-01T00:00:00Z"}]},
    {number: 31, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
     statusCheckRollup: [
       {__typename: "CheckRun", name: "queued-check", conclusion: null, completedAt: "0001-01-01T00:00:00Z"}]},
    {number: 32, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
     statusCheckRollup: [
       {__typename: "CheckRun", name: "flaky-check", conclusion: "FAILURE", completedAt: "2000-01-01T00:00:00Z"},
       {__typename: "CheckRun", name: "flaky-check", conclusion: null, completedAt: "0001-01-01T00:00:00Z"}]},
    {number: 33, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
     statusCheckRollup: [
       {__typename: "CheckRun", name: "ghost-check", conclusion: "FAILURE", completedAt: "0001-01-01T00:00:00Z"},
       {__typename: "StatusContext", context: "pending-status", state: "PENDING", createdAt: "0001-01-01T00:00:00Z"}]}
  ]')
placeholder_output=$(bash "$reader" example/repo main)
expected=$'pr:30:abcdef012\tci_red | medium | PR #30 | old-failure failed at abcdef012 | gh pr checks 30 -R example/repo\npr:32:abcdef012\tci_red | medium | PR #32 | flaky-check failed at abcdef012 | gh pr checks 32 -R example/repo'
if [[ "$placeholder_output" != "$expected" ]]; then
  printf 'placeholder timestamp: expected %q, got %q\n' "$expected" "$placeholder_output" >&2
  exit 1
fi
# Malformed forge output must still fail the read instead of looking clean.
CI_READ_FIXTURE='['
status=0
malformed_output=$(bash "$reader" example/repo main 2>"$scratch/stderr") || status=$?
if [[ "$status" -eq 0 || -n "$malformed_output" || ! -s "$scratch/stderr" ]]; then
  printf 'malformed PR output: expected nonzero status, empty stdout and nonempty stderr, got status %s and stdout %q\n' \
    "$status" "$malformed_output" >&2
  exit 1
fi
printf '%s\n' 'ci-read grace, supersession, identity, conflict, malformed-output, unlabeled-rollup, repository, active-workflow, placeholder-timestamp and control-character regressions passed'
