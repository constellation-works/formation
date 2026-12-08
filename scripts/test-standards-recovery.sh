#!/bin/sh

# Exercise both missing-vendor recovery branches in an isolated checkout.
set -eu

repo_root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$repo_root/.orbit/tmp"
scratch=$(mktemp -d "$repo_root/.orbit/tmp/standards-recovery.XXXXXXXX")
checkout="$scratch/checkout"
mkdir "$checkout"
cp "$repo_root/Makefile" "$checkout/Makefile"
trap 'rm -rf "$scratch"' EXIT

run_check() {
	strict=$1
	expected_status=$2
	if [ "$strict" = "1" ]; then
		expected_diagnostic='error: standards not vendored yet (no docs/standards/check.sh).'
	else
		expected_diagnostic='warning: standards not vendored yet (no docs/standards/check.sh); skipping.'
	fi
	log="$scratch/strict-$strict.log"
	status=0

	if (cd "$checkout" && make --no-print-directory standards-check "STANDARDS_STRICT=$strict") >"$log" 2>&1; then
		:
	else
		status=$?
	fi

	if [ "$status" -ne "$expected_status" ]; then
		printf 'STANDARDS_STRICT=%s: expected exit %s, got %s\n' "$strict" "$expected_status" "$status" >&2
		cat "$log" >&2
		exit 1
	fi
	if ! grep -Fq "$expected_diagnostic" "$log"; then
		printf 'STANDARDS_STRICT=%s: expected diagnostic missing\n' "$strict" >&2
		cat "$log" >&2
		exit 1
	fi
	if ! grep -Fq 'from the repository root: canon fetch && canon sync' "$log"; then
		printf 'STANDARDS_STRICT=%s: Canon recovery guidance missing\n' "$strict" >&2
		cat "$log" >&2
		exit 1
	fi
	if grep -Fq 'sync-standards.sh' "$log"; then
		printf 'STANDARDS_STRICT=%s: legacy recovery guidance remains\n' "$strict" >&2
		cat "$log" >&2
		exit 1
	fi
}

run_check 0 0
run_check 1 2
printf '%s\n' 'standards recovery regression passed'
