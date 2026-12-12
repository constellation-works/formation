#!/usr/bin/env bash
# Negative-case self-test for scripts/check-test-processes.sh: a bare spawn or
# status fails the gate and names the file, while the same child started through
# SpawnedChild passes, and a count below baseline is accepted with a note. A
# scanner error, a missing scanner and an invalid baseline fail the gate, and a
# valid zero-match result passes through the grep fallback too. A bare spawn in a
# tests/support/ helper fails under its support/ name, while support/mod.rs stays
# exempt.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$root/.orbit/tmp"
scratch=$(mktemp -d "$root/.orbit/tmp/processes-test.XXXXXXXX")
mkdir "$scratch/tests"
check="$root/scripts/check-test-processes.sh"
export CHECK_TEST_PROCESSES_TEST_DIR="$scratch/tests"
export CHECK_TEST_PROCESSES_BASELINE="$scratch/baseline.txt"

# A bare spawn over a zero baseline fails and names the file and both counts.
printf 'admiral.rs 0\n' > "$scratch/baseline.txt"
printf '%s\n' 'Command::new("true").spawn().unwrap();' > "$scratch/tests/admiral.rs"
status=0
output=$(bash "$check" 2>"$scratch/reject-stderr") || status=$?
if [[ "$status" -ne 1 ]]; then
  printf 'reject: expected exit 1, got %s\n' "$status" >&2
  exit 1
fi
for want in admiral.rs 1 'baseline 0'; do
  if ! grep -Fq "$want" "$scratch/reject-stderr"; then
    printf 'reject: expected %q in: %s\n' "$want" "$(cat "$scratch/reject-stderr")" >&2
    exit 1
  fi
done
if [[ -n "$output" ]]; then
  printf 'reject: expected empty stdout, got %q\n' "$output" >&2
  exit 1
fi

# A bare status over a zero baseline fails and names the file and both counts.
printf '%s\n' 'Command::new("true").status().unwrap();' > "$scratch/tests/admiral.rs"
status=0
output=$(bash "$check" 2>"$scratch/reject-status-stderr") || status=$?
if [[ "$status" -ne 1 ]]; then
  printf 'reject-status: expected exit 1, got %s\n' "$status" >&2
  exit 1
fi
for want in admiral.rs 1 'baseline 0'; do
  if ! grep -Fq "$want" "$scratch/reject-status-stderr"; then
    printf 'reject-status: expected %q in: %s\n' "$want" "$(cat "$scratch/reject-status-stderr")" >&2
    exit 1
  fi
done
if [[ -n "$output" ]]; then
  printf 'reject-status: expected empty stdout, got %q\n' "$output" >&2
  exit 1
fi

# The same child started through SpawnedChild leaves the count at zero.
printf '%s\n' 'let child = SpawnedChild::spawn(&mut cmd);' > "$scratch/tests/admiral.rs"
if ! bash "$check" >"$scratch/accept-stdout" 2>"$scratch/accept-stderr"; then
  printf 'accept: expected exit 0: %s\n' "$(cat "$scratch/accept-stderr")" >&2
  exit 1
fi

# A count below its baseline is accepted with a ratchet-down note.
printf 'mail.rs 26\n' > "$scratch/baseline.txt"
for _ in $(seq 25); do
  printf '%s\n' 'cmd.output().unwrap();' >> "$scratch/tests/mail.rs"
done
if ! output=$(bash "$check" 2>"$scratch/ratchet-stderr"); then
  printf 'ratchet: expected exit 0: %s\n' "$(cat "$scratch/ratchet-stderr")" >&2
  exit 1
fi
if ! printf '%s' "$output" | grep -Fq 'mail.rs has 25 bare-spawn lines (baseline 26)'; then
  printf 'ratchet: expected the new lower count in %q\n' "$output" >&2
  exit 1
fi

# The cases below each use their own fixtures, so no file from above leaks in.
# They run the guard with a cleared environment and only the PATH they set, so
# a shell function named rg or grep cannot stand in for a missing scanner.
bash_bin=$(type -P bash)
guard_status=0

# link_tools <dir> <tool>...: a directory holding only the named real tools, so
# a case decides which scanners the guard can find.
link_tools() {
  local dir="$1" tool real
  shift
  mkdir "$dir"
  for tool in "$@"; do
    real=$(type -P "$tool") || { printf 'self-test: cannot find %s\n' "$tool" >&2; exit 1; }
    ln -s "$real" "$dir/$tool"
  done
}

# run_guard <label> <PATH> <test dir> <baseline>: records the guard's exit
# status, stdout and stderr under $scratch/<label>.
run_guard() {
  local label="$1" path="$2" dir="$3" base="$4"
  guard_status=0
  env -i PATH="$path" CHECK_TEST_PROCESSES_TEST_DIR="$dir" CHECK_TEST_PROCESSES_BASELINE="$base" \
    "$bash_bin" "$check" >"$scratch/$label.out" 2>"$scratch/$label.err" || guard_status=$?
}

# expect_reject <label> <status> <word>...: the guard exited <status>, wrote
# nothing to stdout, and named each word on stderr.
expect_reject() {
  local label="$1" want="$2" word
  shift 2
  if [[ "$guard_status" -ne "$want" ]]; then
    printf '%s: expected exit %s, got %s: %s\n' "$label" "$want" "$guard_status" "$(cat "$scratch/$label.err")" >&2
    exit 1
  fi
  if [[ -s "$scratch/$label.out" ]]; then
    printf '%s: expected empty stdout, got %q\n' "$label" "$(cat "$scratch/$label.out")" >&2
    exit 1
  fi
  for word in "$@"; do
    if ! grep -Fq "$word" "$scratch/$label.err"; then
      printf '%s: expected %q in: %s\n' "$label" "$word" "$(cat "$scratch/$label.err")" >&2
      exit 1
    fi
  done
}

# expect_ok <label>: the guard exited 0 and printed the clean line.
expect_ok() {
  local label="$1"
  if [[ "$guard_status" -ne 0 ]] || ! grep -Fxq 'test-processes: ok' "$scratch/$label.out"; then
    printf '%s: expected exit 0 and ok, got %s: %s\n' "$label" "$guard_status" "$(cat "$scratch/$label.err")" >&2
    exit 1
  fi
}

# expect_ratchet <label> <count> <baseline>: a lower count remains accepted
# and reports the exact baseline for large, canonical decimal values too.
expect_ratchet() {
  local label="$1" count="$2" baseline_count="$3"
  local expected="test-processes: demo.rs has $count bare-spawn lines (baseline $baseline_count); ratchet the baseline down to $count"
  if [[ "$guard_status" -ne 0 ]] || ! grep -Fxq "$expected" "$scratch/$label.out"; then
    printf '%s: expected exact ratchet line and exit 0, got %s: %s\n' "$label" "$guard_status" "$(cat "$scratch/$label.out")" >&2
    exit 1
  fi
  if [[ -s "$scratch/$label.err" ]]; then
    printf '%s: expected a ratchet note without stderr\n' "$label" >&2
    exit 1
  fi
}

# These cases reproduce both former overflow outcomes with one actual spawn:
# the signed-range overflow looked over budget, while the larger value wrapped
# to one and suppressed the required ratchet note.
mkdir -p "$scratch/signed-overflow/tests" "$scratch/unsigned-overflow/tests"
printf 'demo.rs 9223372036854775808\n' > "$scratch/signed-overflow/baseline.txt"
printf '%s\n' 'Command::new("true").spawn().unwrap();' > "$scratch/signed-overflow/tests/demo.rs"
run_guard signed-overflow "$PATH" "$scratch/signed-overflow/tests" "$scratch/signed-overflow/baseline.txt"
expect_ratchet signed-overflow 1 9223372036854775808

printf 'demo.rs 18446744073709551617\n' > "$scratch/unsigned-overflow/baseline.txt"
printf '%s\n' 'Command::new("true").spawn().unwrap();' > "$scratch/unsigned-overflow/tests/demo.rs"
run_guard unsigned-overflow "$PATH" "$scratch/unsigned-overflow/tests" "$scratch/unsigned-overflow/baseline.txt"
expect_ratchet unsigned-overflow 1 18446744073709551617

# A ripgrep read error (exit 2) fails the gate even though the fixture has no
# bare spawn to count, and the clean line never prints.
mkdir -p "$scratch/rg-error/tests" "$scratch/bin-rg-error"
printf '#!/bin/sh\necho "rg: read error" >&2\nexit 2\n' > "$scratch/bin-rg-error/rg"
chmod +x "$scratch/bin-rg-error/rg"
printf 'admiral.rs 0\n' > "$scratch/rg-error/baseline.txt"
printf '%s\n' 'let child = SpawnedChild::spawn(&mut cmd);' > "$scratch/rg-error/tests/admiral.rs"
run_guard rg-error "$scratch/bin-rg-error:$PATH" "$scratch/rg-error/tests" "$scratch/rg-error/baseline.txt"
expect_reject rg-error 1 'could not scan' admiral.rs

# The same read error from the grep fallback (no rg on PATH) fails the gate.
mkdir -p "$scratch/grep-error/tests"
link_tools "$scratch/bin-grep-error" basename dirname awk
printf '#!/bin/sh\necho "grep: read error" >&2\nexit 2\n' > "$scratch/bin-grep-error/grep"
chmod +x "$scratch/bin-grep-error/grep"
printf 'admiral.rs 0\n' > "$scratch/grep-error/baseline.txt"
printf '%s\n' 'let child = SpawnedChild::spawn(&mut cmd);' > "$scratch/grep-error/tests/admiral.rs"
run_guard grep-error "$scratch/bin-grep-error" "$scratch/grep-error/tests" "$scratch/grep-error/baseline.txt"
expect_reject grep-error 1 'could not scan' admiral.rs

# With neither scanner on PATH the gate fails instead of counting zero.
mkdir -p "$scratch/no-scanner/tests"
link_tools "$scratch/bin-none" basename dirname awk
printf 'admiral.rs 0\n' > "$scratch/no-scanner/baseline.txt"
printf '%s\n' 'let child = SpawnedChild::spawn(&mut cmd);' > "$scratch/no-scanner/tests/admiral.rs"
run_guard no-scanner "$scratch/bin-none" "$scratch/no-scanner/tests" "$scratch/no-scanner/baseline.txt"
expect_reject no-scanner 1 'could not scan' admiral.rs

# A valid zero-match result passes through the grep fallback: its exit 1 is
# "no match", not an error.
mkdir -p "$scratch/grep-zero/tests"
link_tools "$scratch/bin-grep" basename dirname awk grep
printf 'admiral.rs 0\n' > "$scratch/grep-zero/baseline.txt"
printf '%s\n' 'let child = SpawnedChild::spawn(&mut cmd);' > "$scratch/grep-zero/tests/admiral.rs"
run_guard grep-zero "$scratch/bin-grep" "$scratch/grep-zero/tests" "$scratch/grep-zero/baseline.txt"
expect_ok grep-zero

# Duplicate baseline rows fail before comparison, even for a file with a real
# bare spawn, where the old arithmetic path printed the clean line.
mkdir -p "$scratch/duplicate/tests"
printf 'demo.rs 0\ndemo.rs 0\n' > "$scratch/duplicate/baseline.txt"
printf '%s\n' 'Command::new("true").spawn().unwrap();' > "$scratch/duplicate/tests/demo.rs"
run_guard duplicate "$PATH" "$scratch/duplicate/tests" "$scratch/duplicate/baseline.txt"
expect_reject duplicate 1 'duplicates demo.rs'

# A baseline count that is not a decimal number fails before comparison.
mkdir -p "$scratch/bad-count/tests"
printf 'demo.rs x\n' > "$scratch/bad-count/baseline.txt"
printf '%s\n' 'Command::new("true").spawn().unwrap();' > "$scratch/bad-count/tests/demo.rs"
run_guard bad-count "$PATH" "$scratch/bad-count/tests" "$scratch/bad-count/baseline.txt"
expect_reject bad-count 1 'invalid count x'

# A leading-zero baseline count fails closed before comparison: with 9 bare
# spawns against a baseline of 08 the old octal arithmetic errored out of
# both branches and printed the clean line, so the fixture exceeds the stated
# baseline and the guard must exit 1 with empty stdout and no octal error.
mkdir -p "$scratch/leading-zero/tests"
printf 'demo.rs 08\n' > "$scratch/leading-zero/baseline.txt"
for _ in $(seq 9); do
  printf '%s\n' 'Command::new("true").spawn().unwrap();' >> "$scratch/leading-zero/tests/demo.rs"
done
run_guard leading-zero "$PATH" "$scratch/leading-zero/tests" "$scratch/leading-zero/baseline.txt"
expect_reject leading-zero 1 'invalid count 08'
if grep -Fq 'value too great for base' "$scratch/leading-zero.err"; then
  printf 'leading-zero: octal arithmetic leaked into: %s\n' "$(cat "$scratch/leading-zero.err")" >&2
  exit 1
fi
if grep -Fq 'test-processes: ok' "$scratch/leading-zero.out"; then
  printf 'leading-zero: clean line must not print for a leading-zero baseline\n' >&2
  exit 1
fi

# A baseline row with no count fails, even where the fixture has no matches.
mkdir -p "$scratch/short-row/tests"
printf 'demo.rs\n' > "$scratch/short-row/baseline.txt"
printf '%s\n' 'let child = SpawnedChild::spawn(&mut cmd);' > "$scratch/short-row/tests/demo.rs"
run_guard short-row "$PATH" "$scratch/short-row/tests" "$scratch/short-row/baseline.txt"
expect_reject short-row 1 'is not <file> <count>'

# An unbaselined bare spawn in a non-owner helper under tests/support/ fails and
# names the helper by its support/ path, while support/mod.rs (the process-guard
# owner) stays exempt even with a bare spawn of its own.
mkdir -p "$scratch/support-reject/tests/support"
printf 'admiral.rs 0\n' > "$scratch/support-reject/baseline.txt"
printf '%s\n' 'Command::new("true").output().unwrap();' > "$scratch/support-reject/tests/support/admiral.rs"
printf '%s\n' 'Command::new("true").spawn().unwrap();' > "$scratch/support-reject/tests/support/mod.rs"
run_guard support-reject "$PATH" "$scratch/support-reject/tests" "$scratch/support-reject/baseline.txt"
expect_reject support-reject 1 'support/admiral.rs' 'baseline 0'
if grep -Fq 'support/mod.rs' "$scratch/support-reject.err"; then
  printf 'support-reject: the owner support/mod.rs must stay exempt: %s\n' "$(cat "$scratch/support-reject.err")" >&2
  exit 1
fi

# The same helper, baselined under its support/ key, passes: the key is the
# path under tests/, not the bare file name.
mkdir -p "$scratch/support-accept/tests/support"
printf 'support/admiral.rs 1\n' > "$scratch/support-accept/baseline.txt"
printf '%s\n' 'Command::new("true").output().unwrap();' > "$scratch/support-accept/tests/support/admiral.rs"
run_guard support-accept "$PATH" "$scratch/support-accept/tests" "$scratch/support-accept/baseline.txt"
expect_ok support-accept

printf '%s\n' 'test-processes self-test: bare/status, support helper, owned, decimal ratchets, scanner-error and baseline cases passed'
