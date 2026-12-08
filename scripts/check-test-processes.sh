#!/usr/bin/env bash
# scripts/check-test-processes.sh — STD-03 R4/R14/R15/R17/R18/R20: a CLI test
# fixture starts a child or waits on one only through a bounded, panic-safe
# owner. Counts lines matching bare-spawn patterns in each top-level
# `crates/formation/tests/*.rs` and fails when a file exceeds its committed
# baseline in `scripts/test-processes-baseline.txt`.
# A new call site must start the child through `support::SpawnedChild` (reaped
# on unwind, with a deadline and an output cap) or record why it is bounded by
# raising the baseline in the baseline file. A count below its baseline is
# accepted and reported so the baseline can be ratcheted down.
# `tests/support/mod.rs` is the owner and is not counted.
set -euo pipefail
cd "$(dirname "$0")/.."

test_dir="${CHECK_TEST_PROCESSES_TEST_DIR:-crates/formation/tests}"
baseline="${CHECK_TEST_PROCESSES_BASELINE:-scripts/test-processes-baseline.txt}"
# Bracket classes keep one spelling across rg, GNU grep and BSD grep.
pattern='[.]spawn[(][)]|[.]output[(][)]|[.]status[(][)]|wait_with_output'

if [[ ! -f "$baseline" ]]; then
  echo "test-processes: baseline file $baseline is missing" >&2
  exit 1
fi

count_matches() {
  local file="$1"
  local count
  if command -v rg >/dev/null 2>&1; then
    count=$(rg -c -- "$pattern" "$file" || true)
  else
    count=$(grep -Ec -- "$pattern" "$file" || true)
  fi
  printf '%s' "${count:-0}"
}

expected_for() {
  local name="$1"
  local expected
  expected=$(awk -v name="$name" '$1 == name { print $2 }' "$baseline")
  printf '%s' "${expected:-0}"
}

fail=0
for file in "$test_dir"/*.rs; do
  [[ -f "$file" ]] || continue
  name=$(basename "$file")
  count=$(count_matches "$file")
  expected=$(expected_for "$name")
  if [[ "$count" -gt "$expected" ]]; then
    echo "test-processes: $name has $count bare-spawn lines (baseline $expected); start the child through support::SpawnedChild or record why the new call site is bounded" >&2
    fail=1
  elif [[ "$count" -lt "$expected" ]]; then
    echo "test-processes: $name has $count bare-spawn lines (baseline $expected); ratchet the baseline down to $count"
  fi
done

if [[ "$fail" -eq 0 ]]; then
  echo "test-processes: ok"
fi
exit "$fail"
