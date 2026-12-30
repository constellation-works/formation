#!/usr/bin/env bash
# Verify hosted CI on one exact commit before tagging: one completed manual ci.yml
# dispatch whose head SHA is that commit, with both native jobs successful. A run on a
# newer branch head, a pull request run or a run with a cancelled job never counts.
set -euo pipefail

usage() {
    echo "usage: verify-release-ci.sh <full commit sha>" >&2
    exit 2
}

[ "$#" -eq 1 ] || usage
sha=$1
case "$sha" in
    *[!0-9a-f]* | '') usage ;;
esac
[ "${#sha}" -eq 40 ] || usage

runs=$(gh run list --workflow ci.yml --commit "$sha" --limit 50 --json databaseId,event,headSha)
ids=$(jq -r --arg sha "$sha" '.[] | select(.headSha == $sha and .event == "workflow_dispatch") | .databaseId' <<<"$runs")

for id in $ids; do
    run=$(gh run view "$id" --json event,headSha,status,conclusion,jobs)
    if jq -e --arg sha "$sha" '
        .event == "workflow_dispatch" and .headSha == $sha and .status == "completed" and .conclusion == "success"
        and ([.jobs[] | select(.conclusion == "success" and .name != "changes") | .name] | sort
             == ["ci (macos-latest)", "ci (ubuntu-latest)"])' <<<"$run" >/dev/null; then
        echo "verify-release-ci: run $id on $sha: Linux and macOS passed"
        exit 0
    fi
done

echo "verify-release-ci: no completed manual ci.yml run on $sha has both Linux and macOS passing" >&2
echo "verify-release-ci: dispatch one on a temporary branch at that commit (RELEASING.md), then rerun" >&2
exit 1
