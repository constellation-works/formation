#!/usr/bin/env bash
# scripts/check-test-processes.sh — STD-03 R4/R14/R15/R17/R18/R20: a CLI test
# fixture starts a child or waits on one only through a bounded, panic-safe
# owner. Counts lines matching bare-spawn patterns in each top-level
# `crates/formation/tests/*.rs` and in each non-owner helper under
# `crates/formation/tests/support/`, and fails when a file exceeds its committed
# baseline in `scripts/test-processes-baseline.txt`. A helper is keyed by its
# path under `tests/` (`support/<name>.rs`), so it never shares a row with a
# top-level file of the same name.
# A new call site must start the child through `support::SpawnedChild` (reaped
# on unwind, with a deadline and an output cap) or record why it is bounded by
# raising the baseline in the baseline file. A count below its baseline is
# accepted and reported so the baseline can be ratcheted down.
# `tests/support/mod.rs` is the owner and is not counted.
# The guard fails closed: a baseline with duplicate, missing or non-numeric
# rows, and a scanner that exits with an error rather than "no match", fail
# the gate with a diagnostic instead of counting as zero.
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

# Each row is `<file> <count>` with a canonical decimal count (0 or
# [1-9][0-9]*, never a leading-zero form like 08 or 010 that Bash would read
# as octal), and a file appears once. Checked before any comparison, so a bad
# row can never read as zero.
validate_baseline() {
  local problems
  problems=$(awk '
    function report(message) {
      problems = problems (problems == "" ? "" : "; ") message
    }
    NF == 0 || $1 ~ /^#/ { next }
    NF != 2 { report("line " NR " is not <file> <count>"); next }
    $2 !~ /^(0|[1-9][0-9]*)$/ { report("line " NR " has invalid count " $2 " for " $1); next }
    ($1 in seen) { report("line " NR " duplicates " $1 " from line " seen[$1]); next }
    { seen[$1] = NR }
    END { print problems }
  ' "$baseline") || {
    echo "test-processes: could not read baseline file $baseline" >&2
    exit 1
  }
  if [[ -n "$problems" ]]; then
    echo "test-processes: invalid baseline $baseline: $problems" >&2
    exit 1
  fi
}

# Prints the matching-line count for one fixture. Exit 1 is the scanner's "no
# match"; any other failure, including a missing scanner, is an error, not zero.
count_matches() {
  local file="$1"
  local count status=0
  if command -v rg >/dev/null 2>&1; then
    count=$(rg -c -- "$pattern" "$file") || status=$?
  else
    count=$(grep -Ec -- "$pattern" "$file") || status=$?
  fi
  case "$status" in
    0) ;;
    1) count=0 ;;
    *)
      echo "test-processes: could not scan $file (scanner exit $status); fix the fixture or the scanner" >&2
      return 1
      ;;
  esac
  if [[ ! "$count" =~ ^[0-9]+$ ]]; then
    echo "test-processes: could not count matches in $file" >&2
    return 1
  fi
  printf '%s' "$count"
}

expected_for() {
  local name="$1"
  local expected
  expected=$(awk -v name="$name" '$1 == name { print $2 }' "$baseline")
  printf '%s' "${expected:-0}"
}

# Compare canonical decimal strings without converting them to Bash integers.
# Baseline counts are unbounded by the input contract, so arithmetic can wrap
# and reverse either comparison branch.
decimal_gt() {
  local left="$1" right="$2"
  local LC_ALL=C
  if [[ ${#left} -ne ${#right} ]]; then
    [[ ${#left} -gt ${#right} ]]
  else
    [[ "$left" > "$right" ]]
  fi
}

validate_baseline

fail=0
for file in "$test_dir"/*.rs "$test_dir"/support/*.rs; do
  [[ -f "$file" ]] || continue
  name="${file#"$test_dir"/}"
  case "$name" in
    support/mod.rs) continue ;;
  esac
  if ! count=$(count_matches "$file"); then
    fail=1
    continue
  fi
  expected=$(expected_for "$name")
  if decimal_gt "$count" "$expected"; then
    echo "test-processes: $name has $count bare-spawn lines (baseline $expected); start the child through support::SpawnedChild or record why the new call site is bounded" >&2
    fail=1
  elif decimal_gt "$expected" "$count"; then
    echo "test-processes: $name has $count bare-spawn lines (baseline $expected); ratchet the baseline down to $count"
  fi
done

if [[ "$fail" -eq 0 ]]; then
  echo "test-processes: ok"
fi
exit "$fail"
