#!/usr/bin/env bash
# Exercise cleanup-branches.sh in a throwaway repository. An eligible branch and
# a linked worktree's branch are removed; same-named tags and the protected
# main and agent-main branches survive. The fixture then reruns itself under a
# contaminated Git environment whose repository inputs name a decoy repository,
# which must come through unchanged.
set -euo pipefail

fail() {
  printf 'test-cleanup-branches: %s\n' "$*" >&2
  exit 1
}

contaminated_child=0
if [[ "${1:-}" == "--contaminated-child" ]]; then
  # The parent passes decoy inputs. Without them this run would prove nothing.
  [[ -n "${GIT_DIR:-}" && -n "${GIT_CONFIG_COUNT:-}" ]] ||
    fail "contaminated run did not inherit the decoy inputs"
  contaminated_child=1
fi

# A hook, parent shell or `git -c` can export any GIT_* input: repository and
# index paths, object and namespace settings, discovery bounds, and injected
# configuration (GIT_CONFIG_COUNT, GIT_CONFIG_PARAMETERS). Clear them all, then
# pin the global and system config and the identity the fixture commits with.
while IFS= read -r name; do
  case "$name" in
    GIT_*) unset "$name" ;;
  esac
done < <(compgen -e)
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.invalid
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.invalid

root=$(cd "$(dirname "$0")/.." && pwd)
script="$root/scripts/cleanup-branches.sh"
self="$root/scripts/$(basename "$0")"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/cleanup-branches-test.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
# Keep the caller's home and XDG config out, even where an older Git ignores
# GIT_CONFIG_GLOBAL.
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/home/.config"
mkdir -p "$HOME"
tmp_real=$(cd "$tmp" && pwd -P)
repo="$tmp_real/repo"
worktree="$tmp_real/topic-worktree"

# True when $1 is the temporary root or lies beneath it, in either spelling.
under_tmp() {
  case "$1" in
    "$tmp" | "$tmp"/* | "$tmp_real" | "$tmp_real"/*) return 0 ;;
  esac
  return 1
}

# Before the destructive script runs, Git must resolve the checkout $1 to
# itself: its top level and git directory are its own, and every worktree it
# lists is under the temporary root. The cleanup script trusts these answers, so
# a redirected answer stops the fixture here.
verify_fixture_checkout() {
  local dir=$1 expected top gitdir inventory line
  expected=$(cd "$dir" && pwd -P)
  top=$(cd "$dir" && git rev-parse --show-toplevel) ||
    fail "cannot resolve the top level of $dir"
  [[ "$top" == "$expected" ]] ||
    fail "checkout resolves to $top, expected $expected"
  gitdir=$(cd "$dir" && git rev-parse --absolute-git-dir) ||
    fail "cannot resolve the git directory of $dir"
  [[ "$gitdir" == "$expected/.git" ]] ||
    fail "git directory is $gitdir, expected $expected/.git"
  inventory=$(cd "$dir" && git worktree list --porcelain) ||
    fail "cannot list the worktrees of $dir"
  while IFS= read -r line; do
    case "$line" in
      "worktree "*)
        under_tmp "${line#worktree }" ||
          fail "checkout lists a worktree outside the temporary root: ${line#worktree }"
        ;;
    esac
  done <<<"$inventory"
}

run_cleanup_scenario() {
  local expected_refs actual_refs before_refs before_worktrees patch_file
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

  verify_fixture_checkout "$repo"

  # Dry run must report the candidates and preserve refs, registrations and content.
  printf 'untracked fixture content\n' >"$worktree/untracked.txt"
  before_refs=$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')
  before_worktrees=$(git -C "$repo" worktree list --porcelain)
  if ! (cd "$repo" && bash "$script") >"$tmp/dry-output" 2>&1; then
    cat "$tmp/dry-output" >&2
    fail "dry run exited non-zero"
  fi
  grep -F -- "$worktree  branch=topic/done  [DIRTY]" "$tmp/dry-output" >/dev/null ||
    fail "dry run did not list the dirty worktree"
  grep -F -- '  sample  [merged]' "$tmp/dry-output" >/dev/null ||
    fail "dry run did not list the selected branch"
  [[ "$before_refs" == "$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')" ]] ||
    fail "dry run changed refs"
  [[ "$before_worktrees" == "$(git -C "$repo" worktree list --porcelain)" ]] ||
    fail "dry run changed worktree registrations"
  [[ "$(cat "$worktree/untracked.txt")" == 'untracked fixture content' ]] ||
    fail "dry run changed worktree content"

  # Keep patches in the fixture root, and check the dirty content was saved.
  # The script must run inside the fixture: its root is the invoking tree's root.
  if ! (cd "$repo" && TMPDIR="$tmp" bash "$script" --confirm) >"$tmp/output" 2>&1; then
    cat "$tmp/output" >&2
    fail "cleanup-branches.sh exited non-zero in the fixture"
  fi

  patch_file=$(sed -n 's/^Dirty worktree patches saved in: //p' "$tmp/output")/001-topic_done.patch
  [[ -f "$patch_file" ]] || fail "dirty worktree patch was not saved"
  grep -F -- '+untracked fixture content' "$patch_file" >/dev/null ||
    fail "dirty worktree patch does not contain the untracked content"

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
}

decoy_state() {
  git -C "$1" for-each-ref --format='%(refname) %(objectname)'
  git -C "$1" worktree list --porcelain
}

# Rerun this script with the repository inputs a contaminated parent could pass,
# all naming a temporary decoy. The fixture must still pass, and the decoy must
# be exactly as it was before.
run_contaminated_fixture() {
  local decoy="$tmp/decoy" before after
  git init -q -b main "$decoy"
  git -C "$decoy" commit -q --allow-empty -m decoy
  git -C "$decoy" branch doomed
  git -C "$decoy" tag decoy-tag
  git -C "$decoy" worktree add -q "$tmp/decoy-worktree" doomed
  before=$(decoy_state "$decoy")
  if ! env GIT_DIR="$decoy/.git" GIT_WORK_TREE="$decoy" \
    GIT_INDEX_FILE="$decoy/.git/index" \
    GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.worktree GIT_CONFIG_VALUE_0="$decoy" \
    GIT_CONFIG_PARAMETERS="'core.worktree'='$decoy'" \
    bash "$self" --contaminated-child >"$tmp/contaminated-output" 2>&1; then
    cat "$tmp/contaminated-output" >&2
    fail "fixture failed under the contaminated Git environment"
  fi
  after=$(decoy_state "$decoy")
  [[ "$before" == "$after" ]] ||
    fail "decoy repository changed under the contaminated Git environment"
}

run_cleanup_scenario
if [[ "$contaminated_child" -eq 0 ]]; then
  run_contaminated_fixture
  printf '%s\n' 'cleanup-branches fixture passed'
fi
