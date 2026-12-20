#!/usr/bin/env bash
# The sentry's read of red CI on a repository's base branch and its open pull requests,
# and of open pull requests that conflict with their base.
# Read-only. Prints one line per item:
#
#   <fingerprint><TAB>ci_red | <severity> | <run or PR> | <reason> | <command>
#   <fingerprint><TAB>pr_conflict | medium | PR #<n> | <reason> | <command>
#
# Orbit's own `ci_red` attention kind covers only completed runs on the base branch's
# current head, and no pull request, so the sentry reads the forge as well.
#
# Usage: ci-read.sh [--base-only] <owner/name> <base branch> [pr grace minutes, default 15]
# --base-only reads the base branch and no pull request. Use it while repair mode is off:
# an Orbit drain started with --auto-fix repairs the pull requests its runs published, so
# a line for each of them would only cost its reader a turn.
# Exit 0 with no output means a complete read found no failures or conflicts.
# A non-zero exit means the read failed.
set -euo pipefail

usage="usage: ci-read.sh [--base-only] <owner/name> <base branch> [pr grace minutes]"
base_only=0
if [ "${1:-}" = "--base-only" ]; then
  base_only=1
  shift
fi
repo="${1:?$usage}"
base="${2:?$usage}"
grace=${3-15}
# Bound the input before arithmetic, including its length, to avoid overflow and
# arithmetic expression evaluation. One week is the maximum supported delay.
if [[ ! "$grace" =~ ^[0-9]{1,5}$ ]] || (( 10#$grace > 10080 )); then
  echo "error: grace must be a decimal minute count from 0 to 10080" >&2
  exit 2
fi
grace_seconds=$(( 10#$grace * 60 ))
# The repository goes into an API path, so it must be a plain owner/name whose segments are
# not dot segments: `.` or `..` would climb out of the repos endpoint.
owner=${repo%%/*}
name=${repo#*/}
if [[ ! "$repo" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]] ||
  [[ "$owner" == "." || "$owner" == ".." || "$name" == "." || "$name" == ".." ]]; then
  echo "error: repository must be <owner>/<name> with no . or .. segment" >&2
  exit 2
fi

# Base branch: the newest finished run of each active workflow. A cancelled or skipped run
# is superseded, not red. A workflow whose file was deleted or that was disabled keeps its
# last run in the list; nothing will ever run it again, so its run is not read. A workflow
# list longer than one page fails the read rather than hiding a workflow's runs.
workflows=$(gh api "repos/$repo/actions/workflows?per_page=100")
gh run list -R "$repo" --branch "$base" --limit 40 \
  --json databaseId,workflowDatabaseId,workflowName,status,conclusion,headSha |
  jq -r --arg base "$base" --arg repo "$repo" --argjson workflows "$workflows" '
    def clean: gsub("[\u0000-\u001f\u007f-\u009f\u2028\u2029]"; " ");
    if $workflows.total_count > ($workflows.workflows | length)
    then error("more workflows than one page: \($workflows.total_count)") else . end
    | [$workflows.workflows[] | select(.state == "active") | .id] as $active
    | [.[] | select(.status == "completed" and .conclusion != "cancelled" and .conclusion != "skipped")
           | select(.workflowDatabaseId as $id | $active | index($id))]
    | group_by(.workflowDatabaseId) | map(max_by(.databaseId)) | .[]
    | select(.conclusion != "success" and .conclusion != "neutral")
    | "ci:\(.workflowName | clean):\(.headSha[0:9])\tci_red | high | run \(.databaseId) | \(.workflowName | clean) \(.conclusion | clean) on \($base | clean) at \(.headSha[0:9]) | gh run view \(.databaseId) -R \($repo) --log-failed"'

[ "$base_only" -eq 1 ] && exit 0

# Pull requests: a check that failed on the current head and has stayed failed for the
# grace period. A delivery run's own re-run settles a flake within minutes; one that is
# still red after that waits for the sergeant. Only the newest rollup result per logical
# check counts (keeping producer kind, workflow, known CheckRun URL origin and raw
# name/context separate from display text), so a completed re-run can supersede an
# earlier failure without letting an independent check hide it. A missing details URL
# on one attempt of a named-workflow CheckRun matches a known origin in that workflow
# instead of splitting the retry from its failure. A new push changes the fingerprint.
# A conflict with the base is listed at once: nothing clears it by waiting. `mergeable`
# is UNKNOWN while the forge is still computing it, and that is not a conflict. A rollup
# entry with no usable name/context label fails the read; lines are collected before
# printing so a failed read emits no partial output.
gh pr list -R "$repo" --state open --limit 100 \
  --json number,headRefOid,baseRefName,mergeable,statusCheckRollup |
  jq -r --arg repo "$repo" --argjson grace_seconds "$grace_seconds" '
    def clean: gsub("[\u0000-\u001f\u007f-\u009f\u2028\u2029]"; " ");
    def url_origin:
      if type == "string" and test("^[A-Za-z][A-Za-z0-9+.-]*://[^/?#]+")
      then (match("^[A-Za-z][A-Za-z0-9+.-]*://[^/?#]+").string | ascii_downcase)
      else "" end;
    def is_failure:
      . as $c | ["FAILURE", "TIMED_OUT", "STARTUP_FAILURE", "ERROR"] | index($c) != null;
    def usable_label:
      if type != "string" then false else (clean | test("[^ ]")) end;
    def first_label($preferred; $fallback):
      if ($preferred | usable_label) then $preferred
      elif ($fallback | usable_label) then $fallback
      else "" end;
    def check_identity:
      (.__typename // "" | if . == "" then null else . end) as $typename
      | (if $typename == "StatusContext" then first_label(.context; .name)
         else first_label(.name; .context) end) as $raw
      | if ($raw | usable_label | not) then
          error("PR check rollup entry has no usable label (missing both name and context): \(.)")
        else
          (if $typename == "StatusContext" then "StatusContext"
           elif $typename == "CheckRun" then "CheckRun"
           elif (.name | usable_label) then "CheckRun"
           elif (.context | usable_label) then "StatusContext"
           elif ($typename | type) == "string" then $typename
           else "unknown" end) as $kind
          | { kind: $kind,
              workflow: (if $kind == "StatusContext" then "" else (.workflowName // "") end),
              origin: (if $kind == "StatusContext" then "" else (.detailsUrl | url_origin) end),
              raw: $raw }
        end;
    [ .[]
    | { n: .number, h: .headRefOid[0:9], b: (.baseRefName | clean), m: .mergeable,
        f: ([ .statusCheckRollup[]?
             | check_identity as $id
             | { kind: $id.kind, workflow: $id.workflow, origin: $id.origin, raw: $id.raw,
                 check: ($id.raw | clean),
                 result: (.conclusion // .state),
                 timestamp: (((.completedAt // "") | if . == "" then null else . end) // .createdAt // ""
                             | if . == "" then 0 else fromdateiso8601 end) }
           ]
           | sort_by([.timestamp, (if (.result | is_failure) then 0 else 1 end),
                      .kind, .workflow, .raw, .origin])
           | reduce .[] as $entry ([];
               . as $clusters
               | ([ $clusters | to_entries[]
                    | select(.value.kind == $entry.kind
                             and .value.workflow == $entry.workflow
                             and .value.raw == $entry.raw
                             and (.value.origin == $entry.origin
                                  or ($entry.workflow != ""
                                      and (.value.origin == "" or $entry.origin == ""))))
                    | .key ] | .[0]) as $index
               | if $index == null then
                   $clusters + [{ kind: $entry.kind, workflow: $entry.workflow,
                                  origin: $entry.origin, raw: $entry.raw,
                                  entries: [$entry] }]
                 else
                   $clusters | .[$index] |= (.entries += [$entry]
                                             | .origin |= (if . == "" then $entry.origin else . end))
                 end)
           | map(.entries
                 | max_by([.timestamp, (if (.result | is_failure) then 1 else 0 end)])
                 | select(.result | is_failure)
                 | select(.timestamp < (now - $grace_seconds))
                 | .check)) }
    | ( select(.f | length > 0)
        | "pr:\(.n):\(.h)\tci_red | medium | PR #\(.n) | \(.f | unique | join(", ") | .[0:100]) failed at \(.h) | gh pr checks \(.n) -R \($repo)" ),
      ( select(.m == "CONFLICTING")
        | "conflict:\(.n):\(.h)\tpr_conflict | medium | PR #\(.n) | conflicts with \(.b) at \(.h) | gh pr view \(.n) -R \($repo) --json mergeable,headRefName,baseRefName" ) ]
    | .[]'
