#!/usr/bin/env bash
# Exercise the CI reader with a local gh stand-in, including both rollup types.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$root/.orbit/tmp"
scratch=""
unrelated_before_scratch=""
unrelated_during_scratch=""
cleanup() {
  if [[ -n "${scratch:-}" ]]; then rm -rf "$scratch"; fi
  if [[ -n "${unrelated_before_scratch:-}" ]]; then rm -rf "$unrelated_before_scratch"; fi
  if [[ -n "${unrelated_during_scratch:-}" ]]; then rm -rf "$unrelated_during_scratch"; fi
}
trap cleanup EXIT
scratch=$(mktemp -d "$root/.orbit/tmp/ci-read-test.XXXXXXXX")
# The outer run points this at a file in its own scratch so the nested
# empty-matrix check below can verify cleanup of this exact directory.
if [[ "${CI_READ_TEST_EMPTY_IDENTITY_MATRIX:-0}" == 1 && -n "${CI_READ_TEST_SCRATCH_PATH_FILE:-}" ]]; then
  printf '%s\n' "$scratch" > "$CI_READ_TEST_SCRATCH_PATH_FILE"
fi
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
CI_READ_RUNS='[]'
CI_READ_WORKFLOWS='{"total_count":0,"workflows":[]}'
# Every row gives the reader its own rollup and asserts the exit status and both streams.
# Named workflows may match a missing details URL to a lone known origin. With multiple
# known origins, missing-URL attempts form a separate group regardless of timestamp order.
# An unnamed workflow always needs matching origins. An unfinished entry (no result,
# PENDING, EXPECTED, or an empty-string conclusion/state) takes no part in the grouping:
# it neither supersedes a finished entry nor counts as an origin.
if [[ "${CI_READ_TEST_EMPTY_IDENTITY_MATRIX:-0}" != 1 ]]; then
  # Scope the cleanup check to the nested invocation's own scratch, reported
  # through CI_READ_TEST_SCRATCH_PATH_FILE, never to every ci-read-test.*
  # entry in the checkout: a concurrent invocation may create or remove its
  # entry during the check, and matching counts cannot prove identity.
  # The two unrelated fixtures simulate that concurrency deterministically:
  # one entry exists before the nested run and is gone after it, and another
  # appears after the nested run returns but before the assertion.
  unrelated_before_scratch=$(mktemp -d "$root/.orbit/tmp/ci-read-test.XXXXXXXX")
  nested_scratch_file="$scratch/nested-scratch"
  status=0
  empty_output=$(CI_READ_TEST_EMPTY_IDENTITY_MATRIX=1 \
    CI_READ_TEST_SCRATCH_PATH_FILE="$nested_scratch_file" bash "$0" 2>&1) || status=$?
  if [[ "$status" -ne 1 || "$empty_output" != 'identity matrix is empty' ]]; then
    printf 'empty identity matrix: expected exit 1 and the empty-matrix diagnostic, got exit %s and output %q\n' \
      "$status" "$empty_output" >&2
    rm -rf "$unrelated_before_scratch"
    exit 1
  fi
  if [[ ! -s "$nested_scratch_file" ]]; then
    printf '%s\n' 'empty identity matrix: nested invocation did not report its scratch directory' >&2
    rm -rf "$unrelated_before_scratch"
    exit 1
  fi
  nested_scratch=$(cat "$nested_scratch_file")
  case "$nested_scratch" in
    "$root/.orbit/tmp/ci-read-test."*) ;;
    *)
      printf 'empty identity matrix: nested invocation reported an unexpected scratch path %q\n' \
        "$nested_scratch" >&2
      rm -rf "$unrelated_before_scratch"
      exit 1
      ;;
  esac
  unrelated_during_scratch=$(mktemp -d "$root/.orbit/tmp/ci-read-test.XXXXXXXX")
  rm -rf "$unrelated_before_scratch"
  unrelated_before_scratch=""
  if [[ -e "$nested_scratch" ]]; then
    printf 'empty identity matrix: expected nested scratch cleanup, but scratch %s remains\n' \
      "$nested_scratch" >&2
    rm -rf "$unrelated_during_scratch"
    exit 1
  fi
  if [[ ! -e "$unrelated_during_scratch" ]]; then
    printf 'empty identity matrix: unrelated scratch %s was removed during the check\n' \
      "$unrelated_during_scratch" >&2
    exit 1
  fi
  rm -rf "$unrelated_during_scratch"
  unrelated_during_scratch=""
fi
if [[ "${CI_READ_TEST_EMPTY_IDENTITY_MATRIX:-0}" == 1 ]]; then
  : > "$scratch/identity-matrix"
else
jq -nr '
  (now - 120 | todateiso8601) as $recent
  | (now - 1140 | todateiso8601) as $mid
  | (now - 1200 | todateiso8601) as $old
  | def check($name; $result; $time):
      {__typename: "CheckRun", name: $name, conclusion: $result, completedAt: $time};
    def status($context; $result; $time):
      {__typename: "StatusContext", context: $context, state: $result, createdAt: $time};
    def ci($result; $time):
      check("verify"; $result; $time) + {workflowName: "CI"};
    def pr($rollup):
      [{number: 16, headRefOid: "abcdef012345", baseRefName: "main",
        mergeable: "MERGEABLE", statusCheckRollup: $rollup}];
    def red($labels):
      "pr:16:abcdef012\tci_red | medium | PR #16 | \($labels) failed at abcdef012 | gh pr checks 16 -R example/repo";
    def label_error:
      "PR check rollup entry has no usable label (missing both name and context) on PR #16";
  # Columns are case name, exit status, stdout, stderr message and rollup.
    [
      ["checkrun-failure-with-same-name-status-success", 0, red("verify"), "", [
        check("verify"; "FAILURE"; $old),
        status("verify"; "SUCCESS"; $recent)
      ]],
      ["status-failure-with-same-name-checkrun-success", 0, red("verify"), "", [
        status("verify"; "FAILURE"; $old),
        check("verify"; "SUCCESS"; $recent)
      ]],
      ["inferred-checkrun-and-status", 0, red("verify"), "", [
        (check("verify"; "FAILURE"; $old) | del(.__typename)),
        (status("verify"; "SUCCESS"; $recent) | del(.__typename))
      ]],
      ["same-display-name-statuses-with-distinct-raw-labels", 0, red("deploy job"), "", [
        status("deploy\tjob"; "FAILURE"; $old) + {targetUrl: "https://node1.example/1"},
        status("deploy\njob"; "SUCCESS"; $recent) + {targetUrl: "https://node2.example/2"}
      ]],
      ["same-status-context-with-different-target-urls", 0, "", "", [
        status("deploy"; "FAILURE"; $old) + {targetUrl: "https://node1.example/1"},
        status("deploy"; "SUCCESS"; $recent) + {targetUrl: "https://node2.example/2"}
      ]],
      ["same-name-checkruns-in-distinct-workflows", 0, red("verify"), "", [
        ci("FAILURE"; $old),
        check("verify"; "SUCCESS"; $recent) + {workflowName: "Nightly"}
      ]],
      ["same-workflow-with-no-known-origin", 0, "", "", [
        ci("FAILURE"; $old), ci("SUCCESS"; $recent)
      ]],
      ["unnamed-workflow-with-distinct-origins", 0, red("verify"), "", [
        check("verify"; "FAILURE"; $old) + {detailsUrl: "https://ci-a.example/runs/1"},
        check("verify"; "SUCCESS"; $recent) + {detailsUrl: "https://ci-b.example/runs/2"}
      ]],
      ["unnamed-workflow-with-same-origin-different-case-and-path", 0, "", "", [
        check("flaky"; "FAILURE"; $old) + {detailsUrl: "https://ci-a.example/runs/1"},
        check("flaky"; "SUCCESS"; $recent) + {detailsUrl: "https://CI-A.example/runs/2"}
      ]],
      ["same-display-name-checkruns-with-distinct-raw-labels", 0, red("verify job"), "", [
        check("verify\tjob"; "FAILURE"; $old),
        check("verify\njob"; "SUCCESS"; $recent)
      ]],
      ["restored-details-url", 0, "", "", [
        ci("FAILURE"; $old) + {detailsUrl: ""},
        ci("SUCCESS"; $recent) + {detailsUrl: "https://builds.example/runs/21"}
      ]],
      ["retry-omits-details-url-with-one-known-origin", 0, "", "", [
        ci("FAILURE"; $old) + {detailsUrl: "https://builds.example/runs/21"},
        ci("SUCCESS"; $recent)
      ]],
      ["same-workflow-with-distinct-origins", 0, red("verify"), "", [
        ci("FAILURE"; $old) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci("SUCCESS"; $recent) + {detailsUrl: "https://ci-b.example/runs/2"}
      ]],
      ["restored-details-url-with-unnamed-workflow", 0, red("verify"), "", [
        check("verify"; "FAILURE"; $old) + {detailsUrl: ""},
        check("verify"; "SUCCESS"; $recent) + {detailsUrl: "https://builds.example/runs/21"}
      ]],
      ["retry-without-url-after-failure-at-first-origin", 0, red("verify"), "", [
        ci("FAILURE"; $old) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci("SUCCESS"; $mid) + {detailsUrl: "https://ci-b.example/runs/1"},
        ci("SUCCESS"; $recent) + {detailsUrl: ""}
      ]],
      ["retry-without-url-after-tied-origins", 0, red("verify"), "", [
        ci("SUCCESS"; $old) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci("FAILURE"; $old) + {detailsUrl: "https://ci-b.example/runs/1"},
        ci("SUCCESS"; $recent) + {detailsUrl: ""}
      ]],
      ["retry-without-url-after-failure-at-second-origin", 0, red("verify"), "", [
        ci("SUCCESS"; $old) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci("FAILURE"; $mid) + {detailsUrl: "https://ci-b.example/runs/1"},
        ci("SUCCESS"; $recent)
      ]],
      ["failure-without-url-before-two-known-origins", 0, red("verify"), "", [
        ci("FAILURE"; $old) + {detailsUrl: ""},
        ci("SUCCESS"; $mid) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci("SUCCESS"; $recent) + {detailsUrl: "https://ci-b.example/runs/1"}
      ]],
      ["retry-without-url-after-two-paths-on-one-origin", 0, "", "", [
        ci("FAILURE"; $old) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci("FAILURE"; $mid) + {detailsUrl: "https://CI-A.example/runs/2"},
        ci("SUCCESS"; $recent) + {detailsUrl: ""}
      ]],
      ["retry-without-url-clears-only-the-failure-without-url", 0, red("verify"), "", [
        ci("FAILURE"; $old) + {detailsUrl: ""},
        ci("FAILURE"; $mid) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci("SUCCESS"; $mid) + {detailsUrl: "https://ci-b.example/runs/1"},
        ci("SUCCESS"; $recent) + {detailsUrl: ""}
      ]],
      ["unlabeled-successful-status", 5, "", label_error, [
        status(null; "SUCCESS"; $old) | del(.context)
      ]],
      ["unlabeled-failed-checkrun", 5, "", label_error, [
        check(null; "FAILURE"; $old) | del(.name)
      ]],
      ["unlabeled-untyped-failure", 5, "", label_error, [
        {conclusion: "FAILURE", completedAt: $old}
      ]],
      ["empty-labels", 5, "", label_error, [
        status(""; "FAILURE"; $old) + {name: ""}
      ]],
      ["blank-label", 5, "", label_error, [
        check(" \t"; "FAILURE"; $old)
      ]],
      ["unlabeled-entry-with-forge-text", 5, "", label_error, [
        (check(null; "FAILURE"; $old) | del(.name))
        + {workflowName: "entry-text\nforged:3\tci_red\u0085\u2028\u202e"}
      ]],
      ["unlabeled-entry-beside-labeled-failure", 5, "", label_error, [
        (check("verify"; "FAILURE"; $old) | del(.__typename)),
        (status(null; "SUCCESS"; $old) | del(.context))
      ]],
      ["empty-preferred-labels-with-usable-fallbacks", 0, red("deploy, verify"), "", [
        check(""; "FAILURE"; $old) + {context: "verify"},
        status(""; "FAILURE"; $old) + {name: "deploy"}
      ]],
      ["unfinished-second-origin-leaves-superseded-failure", 0, "", "", [
        ci("FAILURE"; $old) + {detailsUrl: ""},
        ci("SUCCESS"; $recent) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci(null; "0001-01-01T00:00:00Z") + {detailsUrl: "https://ci-b.example/runs/2"}
      ]],
      ["unfinished-second-origin-keeps-failure-at-first-origin", 0, red("verify"), "", [
        ci("FAILURE"; $old) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci(null; "0001-01-01T00:00:00Z") + {detailsUrl: "https://ci-b.example/runs/2"}
      ]],
      ["in-progress-without-completion-time-leaves-superseded-failure", 0, "", "", [
        ci("FAILURE"; $old) + {detailsUrl: ""},
        ci("SUCCESS"; $recent) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci(null; null) + {detailsUrl: "https://ci-b.example/runs/2"}
      ]],
      ["pending-status-with-real-time-keeps-older-failure", 0, red("deploy"), "", [
        status("deploy"; "FAILURE"; "2000-01-01T00:00:00Z"),
        status("deploy"; "PENDING"; "2000-01-01T00:01:00Z")
      ]],
      ["success-status-with-real-time-clears-older-failure", 0, "", "", [
        status("deploy"; "FAILURE"; "2000-01-01T00:00:00Z"),
        status("deploy"; "SUCCESS"; "2000-01-01T00:01:00Z")
      ]],
      ["expected-status-with-real-time-keeps-older-failure", 0, red("deploy"), "", [
        status("deploy"; "FAILURE"; "2000-01-01T00:00:00Z"),
        status("deploy"; "EXPECTED"; "2000-01-01T00:01:00Z")
      ]],
      ["empty-conclusion-second-origin-leaves-superseded-failure", 0, "", "", [
        ci("FAILURE"; $old) + {detailsUrl: ""},
        ci("SUCCESS"; $recent) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci(""; "") + {status: "IN_PROGRESS", detailsUrl: "https://ci-b.example/runs/2"}
      ]],
      ["empty-conclusion-null-completed-at-second-origin-leaves-superseded-failure", 0, "", "", [
        ci("FAILURE"; $old) + {detailsUrl: ""},
        ci("SUCCESS"; $recent) + {detailsUrl: "https://ci-a.example/runs/1"},
        ci(""; null) + {status: "IN_PROGRESS", detailsUrl: "https://ci-b.example/runs/2"}
      ]],
      ["empty-conclusion-with-real-time-keeps-older-failure", 0, red("verify"), "", [
        check("verify"; "FAILURE"; $old),
        check("verify"; ""; $recent)
      ]],
      ["empty-state-with-real-time-keeps-older-failure", 0, red("deploy"), "", [
        status("deploy"; "FAILURE"; $old),
        status("deploy"; ""; $recent)
      ]]
    ][]
  # A unit separator preserves empty columns and leaves compact JSON escapes intact.
  | [.[0], (.[1] | tostring), .[2], .[3], (.[4] | pr(.) | tojson)] | join("\u001f")
' > "$scratch/identity-matrix"
fi
if [[ ! -s "$scratch/identity-matrix" ]]; then
  printf '%s\n' 'identity matrix is empty' >&2
  exit 1
fi
while IFS=$'\x1f' read -r case_name expected_status expected_stdout expected_stderr CI_READ_FIXTURE; do
  status=0
  bash "$reader" example/repo main >"$scratch/stdout" 2>"$scratch/stderr" || status=$?
  # Drop jq's input location prefix and compare the complete diagnostic text.
  sed 's/^jq: error (at [^)]*): //' "$scratch/stderr" > "$scratch/diagnostic"
  printf '%s' "${expected_stdout:+$expected_stdout$'\n'}" > "$scratch/expected-stdout"
  printf '%s' "${expected_stderr:+$expected_stderr$'\n'}" > "$scratch/expected-stderr"
  if [[ "$status" -ne "$expected_status" ]] ||
    ! cmp -s "$scratch/expected-stdout" "$scratch/stdout" ||
    ! cmp -s "$scratch/expected-stderr" "$scratch/diagnostic"; then
    printf 'check identity (%s): expected exit %s, stdout %q, stderr %q; got exit %s, stdout %q, stderr %q\n' \
      "$case_name" "$expected_status" "$expected_stdout" "$expected_stderr" "$status" \
      "$(cat "$scratch/stdout")" "$(cat "$scratch/diagnostic")" >&2
    exit 1
  fi
done < "$scratch/identity-matrix"

# The same logical check on another PR cannot supersede an older failure.
CI_READ_FIXTURE=$(jq -cn '
  (now - 1200 | todateiso8601) as $old
  | (now - 120 | todateiso8601) as $recent
  | [
      {number: 16, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", conclusion: "FAILURE", completedAt: $old}
       ]},
      {number: 17, headRefOid: "abcdef012345", baseRefName: "main", mergeable: "MERGEABLE",
       statusCheckRollup: [
         {__typename: "CheckRun", name: "verify", workflowName: "CI", conclusion: "SUCCESS", completedAt: $recent}
       ]}
    ]')
pr_isolation_output=$(bash "$reader" example/repo main)
expected=$'pr:16:abcdef012\tci_red | medium | PR #16 | verify failed at abcdef012 | gh pr checks 16 -R example/repo'
if [[ "$pr_isolation_output" != "$expected" ]]; then
  printf 'cross-PR check isolation: expected %q, got %q\n' "$expected" "$pr_isolation_output" >&2
  exit 1
fi

# Conflicts are immediate and independent of check rollup results.
CI_READ_FIXTURE='[{"number":3,"headRefOid":"fedcba987654","baseRefName":"main","mergeable":"CONFLICTING","statusCheckRollup":[]}]'
conflict_output=$(bash "$reader" example/repo main)
expected=$'conflict:3:fedcba987\tpr_conflict | medium | PR #3 | conflicts with main at fedcba987 | gh pr view 3 -R example/repo --json mergeable,headRefName,baseRefName'
if [[ "$conflict_output" != "$expected" ]]; then
  printf 'conflict: expected %q, got %q\n' "$expected" "$conflict_output" >&2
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
