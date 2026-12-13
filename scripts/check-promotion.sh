#!/bin/sh

# Verify post-release promotion of an exact release tag to main (STD-16 R8-R10).
# Read-only check script: never pushes or mutates branches.
#
# Usage:
#   scripts/check-promotion.sh pre <tag> [remote]
#   scripts/check-promotion.sh post <tag> [remote] [--after-hotfix]
set -eu

usage() {
	printf 'usage: %s pre <tag> [remote]\n' "$0" >&2
	printf '       %s post <tag> [remote] [--after-hotfix]\n' "$0" >&2
	exit 2
}

if [ "$#" -lt 2 ]; then
	usage
fi

mode=$1
tag=$2
shift 2

remote=origin
after_hotfix=false
while [ "$#" -gt 0 ]; do
	case "$1" in
		--after-hotfix)
			after_hotfix=true
			;;
		-*)
			usage
			;;
		*)
			remote=$1
			;;
	esac
	shift
done

if ! release=$(git rev-parse --verify "refs/tags/${tag}^{commit}" 2>/dev/null); then
	printf 'error: tag %s does not resolve to a local commit\n' "$tag" >&2
	exit 1
fi

if ! git rev-parse --verify --quiet "refs/remotes/${remote}/agent-main" >/dev/null; then
	printf 'error: remote branch %s/agent-main does not exist (run git fetch %s)\n' "$remote" "$remote" >&2
	exit 1
fi

if ! git rev-parse --verify --quiet "refs/remotes/${remote}/main" >/dev/null; then
	printf 'error: remote branch %s/main does not exist; bootstrap %s/main before promotion\n' "$remote" "$remote" >&2
	exit 1
fi

case "$mode" in
	pre)
		if [ "$after_hotfix" = "true" ]; then
			usage
		fi
		# R8: tagged commit must be on agent-main.
		if ! git merge-base --is-ancestor "$release" "${remote}/agent-main"; then
			printf 'error: tag %s (%s) is not an ancestor of %s/agent-main\n' "$tag" "$release" "$remote" >&2
			exit 1
		fi
		# R9: prospective merge of main and tag must be conflict-free and match the tag tree exactly.
		if ! merged=$(git merge-tree --write-tree "${remote}/main" "$release" 2>&1); then
			printf 'error: merging %s/main with %s failed or conflicted:\n%s\n' "$remote" "$tag" "$merged" >&2
			exit 1
		fi
		merged_tree=$(printf '%s\n' "$merged" | sed -n '1p')
		tag_tree=$(git rev-parse "${release}^{tree}")
		if [ "$merged_tree" != "$tag_tree" ]; then
			printf 'error: prospective merge tree %s differs from %s tree %s (unreconciled change on %s/main)\n' "$merged_tree" "$tag" "$tag_tree" "$remote" >&2
			exit 1
		fi
		printf 'promotion pre-check OK: tag=%s commit=%s tree=%s\n' "$tag" "$release" "$tag_tree"
		;;
	post)
		# R10: main HEAD must be a merge commit whose second parent (or second parent's
		# first parent after an ours-merge hotfix promotion) is the exact tagged commit,
		# and main's tree must match the tag's tree.
		if [ "$after_hotfix" = "true" ]; then
			parent_ref="${remote}/main^2^1"
		else
			parent_ref="${remote}/main^2"
		fi
		if ! promoted=$(git rev-parse --verify "${parent_ref}^{commit}" 2>/dev/null); then
			printf 'error: %s/main is not a promotion merge commit (missing %s)\n' "$remote" "$parent_ref" >&2
			exit 1
		fi
		if [ "$promoted" != "$release" ]; then
			printf 'error: promoted commit %s (%s) does not match tag %s (%s)\n' "$promoted" "$parent_ref" "$tag" "$release" >&2
			exit 1
		fi
		if ! git merge-base --is-ancestor "$promoted" "${remote}/agent-main"; then
			printf 'error: promoted commit %s is not an ancestor of %s/agent-main\n' "$promoted" "$remote" >&2
			exit 1
		fi
		if ! git diff --quiet "$promoted" "${remote}/main"; then
			printf 'error: %s/main tree differs from promoted commit %s\n' "$remote" "$promoted" >&2
			exit 1
		fi
		printf 'promoted %s\n' "$promoted"
		;;
	*)
		usage
		;;
esac
