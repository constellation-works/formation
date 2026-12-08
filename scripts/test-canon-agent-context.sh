#!/bin/sh

# Exercise STD-11 R11 managed-block exemptions and over-limit rejection in an isolated git fixture.
set -eu

repo_root=$(cd "$(dirname "$0")/.." && pwd)
checker="$repo_root/docs/standards/STD-11-agent-context/checks/agent-context.sh"
if [ ! -f "$checker" ]; then
	printf 'missing portable checker: %s\n' "$checker" >&2
	exit 1
fi

mkdir -p "$repo_root/.orbit/tmp"
scratch=$(mktemp -d "$repo_root/.orbit/tmp/canon-agent-context.XXXXXXXX")
fixture="$scratch/fixture"
mkdir "$fixture"
git -C "$fixture" init -q
trap 'rm -rf "$scratch"' EXIT

long_paragraph=$(awk 'BEGIN { for (i = 0; i < 540; i++) printf "a"; printf "\n" }')

run_case() {
	name=$1
	expected_status=$2
	expected_pattern=$3
	log="$scratch/$name.log"
	status=0

	if (cd "$fixture" && sh "$checker") >"$log" 2>&1; then
		:
	else
		status=$?
	fi

	if [ "$status" -ne "$expected_status" ]; then
		printf '%s: expected exit %s, got %s\n' "$name" "$expected_status" "$status" >&2
		cat "$log" >&2
		exit 1
	fi
	if [ -n "$expected_pattern" ] && ! grep -Fq "$expected_pattern" "$log"; then
		printf '%s: expected finding missing: %s\n' "$name" "$expected_pattern" >&2
		cat "$log" >&2
		exit 1
	fi
	if [ -z "$expected_pattern" ] && [ -s "$log" ]; then
		printf '%s: expected empty output, got:\n' "$name" >&2
		cat "$log" >&2
		exit 1
	fi
}

cat >"$fixture/AGENTS.md" <<EOF
# Fixture guide

Short intro.

<!-- canon:begin -->
$long_paragraph
<!-- canon:end -->
EOF
run_case "canon-managed-exempt" 0 ""

cat >"$fixture/AGENTS.md" <<EOF
# Fixture guide

Short intro.

<!-- constellation-standards:begin -->
$long_paragraph
<!-- constellation-standards:end -->
EOF
run_case "legacy-managed-exempt" 0 ""

cat >"$fixture/AGENTS.md" <<EOF
# Fixture guide

Short intro.

<!-- canon:begin -->
$long_paragraph
<!-- canon:end -->

$long_paragraph
EOF
run_case "ordinary-over-limit-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 9: 540 characters, limit 500"

printf '%s\n' 'canon agent-context regression passed'
