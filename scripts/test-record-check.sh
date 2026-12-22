#!/usr/bin/env bash
# Exercise the shipped record check with a fake `orbit`: no network, no real records.
set -euo pipefail

reader="$(cd "$(dirname "$0")/.." && pwd)/plugin/skills/formation/scripts/record-check.sh"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/formation-test-record-check.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
mkdir "$scratch/bin"
cat > "$scratch/bin/orbit" <<'FAKE'
#!/bin/sh
printf '%s\n' "$*" >> "$RECORD_CALLS"
printf '%s\n' "$RECORD_TASK"
FAKE
chmod +x "$scratch/bin/orbit"
export PATH="$scratch/bin:$PATH" RECORD_CALLS="$scratch/calls"

# An ID that is not a plain word is refused before any read.
export RECORD_TASK='{}'
: > "$RECORD_CALLS"
for invalid in '-x=sol' '--json=sol' 'TASK-1;x=sol' 'TASK-1$x=sol' 'TASK-1`x`=sol' "TASK-1'=sol" 'TASK 1=sol' '=sol'; do
  status=0
  output=$(bash "$reader" hm_host/ws_demo "$invalid" 2>"$scratch/stderr") || status=$?
  if [[ "$status" -ne 2 || -n "$output" || ! -s "$scratch/stderr" ]]; then
    printf 'record %q: expected exit 2 with empty stdout and a stderr line, got status %s, stdout %q\n' \
      "$invalid" "$status" "$output" >&2
    exit 1
  fi
done
if [[ -s "$RECORD_CALLS" ]]; then
  printf 'an invalid record reached orbit: %s\n' "$(cat "$RECORD_CALLS")" >&2
  exit 1
fi

# A mismatch prints one line, with controls and direction marks in the stored crew as spaces.
RECORD_TASK=$(jq -cn '{id: "TASK-1.a_b", crew: "terra\u202e\u001bx", orchestrator: "sol", tags: []}')
output=$(bash "$reader" hm_host/ws_demo TASK-1.a_b=sol)
if [[ "$output" != "record:TASK-1.a_b"$'\t'*"terra x"*" | orbit --workspace hm_host/ws_demo task show TASK-1.a_b" ]] ||
  [[ "$output" == *$'\n'* ]]; then
  printf 'mismatch line: got %q\n' "$output" >&2
  exit 1
fi
printf 'record-check task ID and display cases passed\n'
