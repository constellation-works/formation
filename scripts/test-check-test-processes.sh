#!/usr/bin/env bash
# Negative-case self-test for scripts/check-test-processes.sh: a bare spawn or
# status fails the gate and names the file, while the same child started through
# SpawnedChild passes, and a count below baseline is accepted with a note.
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

printf '%s\n' 'test-processes self-test: bare/status, owned and ratchet-down cases passed'
