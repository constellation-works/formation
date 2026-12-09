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

git_excludes="$scratch/git-excludes"
printf '%s\n' 'AGENTS.md' >"$git_excludes"

long_paragraph=$(awk 'BEGIN { for (i = 0; i < 540; i++) printf "a"; printf "\n" }')

run_case() {
	name=$1
	expected_status=$2
	expected_pattern=$3
	config_mode=$4
	case_name="$name-$config_mode"
	log="$scratch/$case_name.log"
	status=0

	# The checker discovers tracked files even when the caller excludes AGENTS.md.
	git -C "$fixture" add -f -- AGENTS.md
	if ! git -C "$fixture" ls-files --error-unmatch -- AGENTS.md >/dev/null; then
		printf '%s: fixture AGENTS.md was not indexed\n' "$case_name" >&2
		exit 1
	fi

	if [ "$config_mode" = "ignored" ]; then
		if (cd "$fixture" && GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.excludesFile GIT_CONFIG_VALUE_0="$git_excludes" sh "$checker") >"$log" 2>&1; then
			:
		else
			status=$?
		fi
	elif (cd "$fixture" && sh "$checker") >"$log" 2>&1; then
		:
	else
		status=$?
	fi

	if [ "$status" -ne "$expected_status" ]; then
		printf '%s: expected exit %s, got %s\n' "$case_name" "$expected_status" "$status" >&2
		cat "$log" >&2
		exit 1
	fi
	if [ -n "$expected_pattern" ] && ! grep -Fq "$expected_pattern" "$log"; then
		printf '%s: expected finding missing: %s\n' "$case_name" "$expected_pattern" >&2
		cat "$log" >&2
		exit 1
	fi
	if [ -z "$expected_pattern" ] && [ -s "$log" ]; then
		printf '%s: expected empty output, got:\n' "$case_name" >&2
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
run_case "canon-managed-exempt" 0 "" normal
run_case "canon-managed-exempt" 0 "" ignored

cat >"$fixture/AGENTS.md" <<EOF
# Fixture guide

Short intro.

<!-- constellation-standards:begin -->
$long_paragraph
<!-- constellation-standards:end -->
EOF
run_case "legacy-managed-exempt" 0 "" normal
run_case "legacy-managed-exempt" 0 "" ignored

cat >"$fixture/AGENTS.md" <<EOF
# Fixture guide

$long_paragraph

<!-- canon:begin -->
$long_paragraph
<!-- canon:end -->

$long_paragraph
EOF
run_case "ordinary-before-and-after-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 3: 540 characters, limit 500" normal
run_case "ordinary-before-and-after-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 9: 540 characters, limit 500" normal
run_case "ordinary-before-and-after-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 3: 540 characters, limit 500" ignored
run_case "ordinary-before-and-after-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 9: 540 characters, limit 500" ignored

cat >"$fixture/AGENTS.md" <<EOF
# Fixture guide

Mention \`<!-- canon:begin -->\` inline in normal prose.

$long_paragraph
EOF
run_case "inline-marker-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 5: 540 characters, limit 500" normal
run_case "inline-marker-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 5: 540 characters, limit 500" ignored

cat >"$fixture/AGENTS.md" <<EOF
# Fixture guide

Mention <!-- canon:begin --> inline without backticks.

$long_paragraph
EOF
run_case "inline-plain-marker-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 5: 540 characters, limit 500" normal
run_case "inline-plain-marker-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 5: 540 characters, limit 500" ignored

cat >"$fixture/AGENTS.md" <<EOF
# Fixture guide

| Marker | Role |
| --- | --- |
| <!-- canon:begin --> | Opens managed block |

$long_paragraph
EOF
run_case "table-marker-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 7: 540 characters, limit 500" normal
run_case "table-marker-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 7: 540 characters, limit 500" ignored

cat >"$fixture/AGENTS.md" <<EOF
# Fixture guide

\`\`\`markdown
<!-- canon:begin -->
\`\`\`

$long_paragraph
EOF
run_case "fenced-marker-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 7: 540 characters, limit 500" normal
run_case "fenced-marker-rejected" 1 "STD-11 §R11 ./AGENTS.md: line 7: 540 characters, limit 500" ignored

printf '%s\n' 'canon agent-context regression passed with normal and ignored AGENTS.md configurations'
