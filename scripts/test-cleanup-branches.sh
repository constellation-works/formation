#!/usr/bin/env bash
# Exercise cleanup-branches.sh in a throwaway repository. An eligible branch and
# a linked worktree's branch are removed; same-named tags and the protected
# main and agent-main branches survive.
set -euo pipefail

# A hook or parent shell may export these; they would point the fixture's git
# commands at the real repository. The global and system config are skipped so
# the fixture does not depend on the caller's settings.
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.invalid
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.invalid

root=$(cd "$(dirname "$0")/.." && pwd)
script="$root/scripts/cleanup-branches.sh"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/cleanup-branches-test.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
repo="$tmp/repo"
worktree="$tmp/topic-worktree"

fail() {
  printf 'test-cleanup-branches: %s\n' "$*" >&2
  exit 1
}

git init -q -b main "$repo"
git -C "$repo" commit -q --allow-empty -m base
git -C "$repo" branch agent-main
git -C "$repo" branch sample
git -C "$repo" branch topic/done
# Added before the tags, so this checkout does not see an ambiguous name.
git -C "$repo" worktree add -q "$worktree" topic/done
# Each tag shares its branch's short spelling, so %(refname:short) qualifies it.
git -C "$repo" tag main
git -C "$repo" tag agent-main
git -C "$repo" tag sample
git -C "$repo" tag topic/done

# The script must run inside the fixture: its root is the invoking tree's root.
if ! (cd "$repo" && bash "$script") >"$tmp/output" 2>&1; then
  cat "$tmp/output" >&2
  fail "cleanup-branches.sh exited non-zero in the fixture"
fi

# for-each-ref lists refs in byte order, which is the order expected here.
expected_refs='refs/heads/agent-main
refs/heads/main
refs/tags/agent-main
refs/tags/main
refs/tags/sample
refs/tags/topic/done'
actual_refs=$(git -C "$repo" for-each-ref --format='%(refname)')
if [[ "$actual_refs" != "$expected_refs" ]]; then
  printf 'refs after cleanup:\n%s\nexpected:\n%s\n' "$actual_refs" "$expected_refs" >&2
  fail "refs after cleanup differ from the expected set"
fi

if [[ -e "$worktree" ]]; then
  fail "linked worktree survived cleanup: $worktree"
fi

printf '%s\n' 'cleanup-branches fixture passed'
