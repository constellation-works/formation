#!/usr/bin/env bash
# Exercise cleanup-branches.sh in a throwaway repository. An eligible branch and
# a linked worktree's branch are removed; same-named tags and the protected
# main and agent-main branches survive. The fixture then reruns itself under a
# contaminated Git environment whose repository inputs name a decoy repository,
# which must come through unchanged. Further cases cover ignored files (saved
# and restored, with CACHEDIR.TAG build output left out), a worktree kept when
# those files cannot be saved, an unmerged commit restored from the reported
# backup ref (including a missing detached worktree pinned before pruning or
# kept when pinning fails), a worktree kept when it changes after the
# listing, intent-to-add (git add -N) worktrees whose saved staged and
# working-tree patches restore cleanly with git apply, and a selected worktree
# kept when it contains a nested invoking, agent-main, locked, hidden-edit,
# unsavable (a symlink to a directory, or ignored files over the size cap)
# checkout under an ignored directory; the dry run marks each such outer
# worktree CONTAINS_KEPT, as --confirm keeps it. Where a staying worktree's
# rebase state cannot be read, the dry run marks the branches --confirm keeps.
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

  patch_dir=$(sed -n 's/^Worktree backups saved in: //p' "$tmp/output")
  patch_file="$patch_dir/001-topic_done.patch"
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

# Ignored user files are marked, archived and restored. A directory whose
# CACHEDIR.TAG carries the cachedir signature is build output: named, not saved.
ignored_files_are_saved_and_build_output_is_not() {
  local repo="$tmp_real/ignored-repo"
  local invoking="$tmp_real/ignored-invoking"
  local clean="$tmp_real/ignored-clean"
  local dirty="$tmp_real/ignored-dirty"
  local out="$tmp/ignored-out"
  local err="$tmp/ignored-err"
  local restored="$tmp/ignored-restored"
  local tag='Signature: 8a477f597d28d172789f06886806bc55'
  local newline_name="deep file"$'\n'"name.local"
  local line archive

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch merged-topic
  git -C "$repo" branch dirty-topic
  git -C "$repo" worktree add -q -b invoking-branch "$invoking" main
  git -C "$repo" worktree add -q "$clean" merged-topic
  git -C "$repo" worktree add -q "$dirty" dirty-topic
  printf '%s\n' '*.local' '-odd' 'target/' 'built/' >"$repo/.git/info/exclude"

  mkdir -p "$clean/target/debug"
  printf '%s\n' "$tag" >"$clean/target/CACHEDIR.TAG"
  printf 'rebuildable\n' >"$clean/target/debug/out"

  if ! (cd "$invoking" && TMPDIR="$tmp" bash "$script") >"$out" 2>"$err"; then
    cat "$err" >&2
    fail "dry run with only build output failed"
  fi
  grep -F -- "$clean  branch=merged-topic  [clean]" "$out" >/dev/null ||
    fail "build output alone was not marked clean: $(cat "$out")"

  printf 'secret\n' >"$clean/.env.local"
  mkdir -p "$clean/notes" "$clean/sub/target" "$clean/built"
  printf 'nested\n' >"$clean/notes/$newline_name"
  printf 'a name like an option\n' >"$clean/-odd"
  printf 'no tag\n' >"$clean/sub/target/data"
  printf 'Signature: another\n' >"$clean/built/CACHEDIR.TAG"
  printf 'beside an edit\n' >"$dirty/beside.local"
  printf 'tracked edit\n' >"$dirty/untracked.txt"

  if ! (cd "$invoking" && TMPDIR="$tmp" bash "$script") >"$out" 2>"$err"; then
    cat "$err" >&2
    fail "dry run with ignored files failed"
  fi
  grep -F -- "$clean  branch=merged-topic  [IGNORED]" "$out" >/dev/null ||
    fail "ignored worktree was not marked IGNORED: $(cat "$out")"
  grep -F -- "$dirty  branch=dirty-topic  [DIRTY, IGNORED]" "$out" >/dev/null ||
    fail "dirty ignored worktree marks differ: $(cat "$out")"

  if ! (cd "$invoking" && TMPDIR="$tmp" bash "$script" --confirm) >"$out" 2>"$err"; then
    cat "$err" >&2
    cat "$out" >&2
    fail "confirm with ignored files failed"
  fi
  [[ ! -e "$clean" && ! -e "$dirty" ]] ||
    fail "worktrees with saved ignored files survived"
  grep -F -- "Not saving build output: $clean/target" "$out" >/dev/null ||
    fail "build output was not named and left out: $(cat "$out")"

  mkdir -p "$restored"
  while IFS= read -r line; do
    [[ "$line" == "Saved ignored files: "* ]] || continue
    archive=${line#Saved ignored files: }
    archive=${archive%% (*}
    tar -xf "$archive" -C "$restored"
  done <"$out"
  [[ "$(cat "$restored/.env.local")" == "secret" ]] ||
    fail "ignored .env.local was not restored"
  [[ "$(cat "$restored/notes/$newline_name")" == "nested" ]] ||
    fail "ignored file with a newline in its name was not restored"
  [[ "$(cat "$restored/-odd")" == "a name like an option" ]] ||
    fail "ignored file named like an option was not restored"
  [[ "$(cat "$restored/sub/target/data")" == "no tag" ]] ||
    fail "ignored directory without a cachedir tag was not restored"
  [[ "$(cat "$restored/built/CACHEDIR.TAG")" == "Signature: another" ]] ||
    fail "invalid CACHEDIR.TAG was not restored"
  [[ "$(cat "$restored/beside.local")" == "beside an edit" ]] ||
    fail "ignored file beside an untracked edit was not restored"
  [[ ! -e "$restored/target" ]] ||
    fail "tagged build output was saved"
}

# A worktree stays when its ignored files exceed the size cap or cannot be read.
ignored_files_that_cannot_be_saved_keep_the_worktree() {
  local repo="$tmp_real/unsavable-repo"
  local invoking="$tmp_real/unsavable-invoking"
  local large_wt="$tmp_real/unsavable-large"
  local unread_wt="$tmp_real/unsavable-unread"
  local ok_wt="$tmp_real/unsavable-ok"
  local out="$tmp/unsavable-out"
  local err="$tmp/unsavable-err"
  local rc=0

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch large-topic
  git -C "$repo" branch unread-topic
  git -C "$repo" branch ok-topic
  git -C "$repo" worktree add -q -b invoking-branch "$invoking" main
  git -C "$repo" worktree add -q "$large_wt" large-topic
  git -C "$repo" worktree add -q "$unread_wt" unread-topic
  git -C "$repo" worktree add -q "$ok_wt" ok-topic
  printf '%s\n' '*.local' >"$repo/.git/info/exclude"
  dd if=/dev/zero of="$large_wt/large.local" bs=20000 count=1 2>/dev/null
  printf 'mine\n' >"$unread_wt/unreadable.local"
  chmod 000 "$unread_wt/unreadable.local"

  set +e
  (cd "$invoking" && TMPDIR="$tmp" CLEANUP_BRANCHES_IGNORED_MAX_BYTES=15000 \
    bash "$script" --confirm) >"$out" 2>"$err"
  rc=$?
  set -e
  chmod u+r "$unread_wt/unreadable.local" 2>/dev/null || true

  [[ "$rc" -eq 1 ]] || {
    cat "$err" >&2
    fail "unsavable confirm exited $rc"
  }
  grep -F 'the .ignored.tar holds over 15000 bytes' "$err" >/dev/null ||
    fail "size limit was not reported: $(cat "$err")"
  grep -F "failed to save ignored files; keeping worktree: $large_wt" "$err" >/dev/null ||
    fail "oversized worktree was not kept: $(cat "$err")"
  grep -F "failed to save ignored files; keeping worktree: $unread_wt" "$err" >/dev/null ||
    fail "unreadable worktree was not kept: $(cat "$err")"
  [[ -e "$large_wt/large.local" ]] || fail "oversized ignored file was deleted"
  [[ -e "$unread_wt/unreadable.local" ]] || fail "unreadable ignored file was deleted"
  [[ ! -e "$ok_wt" ]] || fail "a worktree whose files could be saved was kept"
  if grep -F 'Saved ignored files' "$out" >/dev/null; then
    fail "ignored files were reported saved: $(cat "$out")"
  fi
}

# An unmerged branch tip is pinned under refs/cleanup-backups/ and can be
# restored from the ref the script reports, after unreachable objects are gone.
unmerged_commit_is_restored_from_the_reported_ref() {
  local repo="$tmp_real/unmerged-repo"
  local restored="$tmp_real/unmerged-restored"
  local out="$tmp/unmerged-out"
  local err="$tmp/unmerged-err"
  local tip line rest pair ref sha

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" checkout -q -b unmerged-local
  printf 'local\n' >"$repo/local.txt"
  git -C "$repo" add local.txt
  git -C "$repo" commit -q -m 'unmerged local'
  tip=$(git -C "$repo" rev-parse HEAD)
  git -C "$repo" checkout -q main

  if ! (cd "$repo" && TMPDIR="$tmp" bash "$script" --confirm) >"$out" 2>"$err"; then
    cat "$err" >&2
    fail "unmerged confirm failed"
  fi
  if git -C "$repo" show-ref --verify --quiet refs/heads/unmerged-local; then
    fail "unmerged-local branch was not deleted"
  fi
  line=$(grep -F 'Preserved unmerged tip:' "$out" | grep -F 'branch: unmerged-local' | head -n 1)
  [[ -n "$line" ]] || fail "no preserved tip reported: $(cat "$out")"
  rest=${line#Preserved unmerged tip: }
  pair=${rest%% (*}
  ref=${pair% *}
  sha=${pair##* }
  [[ "$ref" == refs/cleanup-backups/* ]] ||
    fail "reported ref is not under refs/cleanup-backups: $ref"
  [[ "$sha" == "$tip" ]] || fail "reported sha $sha does not match tip $tip"
  grep -F 'Unmerged tips preserved under: refs/cleanup-backups/' "$out" >/dev/null ||
    fail "backup namespace was not reported: $(cat "$out")"
  git -C "$repo" reflog expire --expire=now --all
  git -C "$repo" gc -q --prune=now
  [[ "$(git -C "$repo" rev-parse "${ref}^{commit}")" == "$tip" ]] ||
    fail "backup ref did not survive pruning unreachable objects"
  [[ "$(git -C "$repo" log -1 --format=%s "$ref")" == "unmerged local" ]] ||
    fail "backup ref does not point at the unmerged commit"
  git -C "$repo" branch restored-local "$ref"
  git -C "$repo" worktree add -q "$restored" restored-local
  [[ "$(cat "$restored/local.txt")" == "local" ]] ||
    fail "file restored from the reported ref differs"
}

# During confirm, Git's worktree prune is the first destructive step. A shim
# changes the selected checkout there, after discovery and before removal.
worktree_changed_after_listing_is_kept() {
  local repo="$tmp_real/changed-repo"
  local kept="$tmp_real/changed-kept"
  local other="$tmp_real/changed-other"
  local out="$tmp/changed-out"
  local err="$tmp/changed-err"
  local shim="$tmp_real/changed-shim"
  local real_git rc=0
  real_git=$(command -v git)

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch merged-topic
  git -C "$repo" branch other-topic
  git -C "$repo" worktree add -q "$kept" merged-topic
  git -C "$repo" worktree add -q "$other" other-topic

  mkdir -p "$shim"
  cat >"$shim/git" <<EOF
#!/usr/bin/env bash
if [ "\$1" = worktree ] && [ "\$2" = prune ]; then
  $(printf '%q' "$real_git") -C $(printf '%q' "$kept") checkout -q --detach >&2 || exit 99
fi
exec $(printf '%q' "$real_git") "\$@"
EOF
  chmod +x "$shim/git"

  set +e
  (cd "$repo" && TMPDIR="$tmp" PATH="$shim:$PATH" bash "$script" --confirm) >"$out" 2>"$err"
  rc=$?
  set -e
  [[ "$rc" -eq 1 ]] || {
    cat "$err" >&2
    cat "$out" >&2
    fail "changed-after-listing confirm exited $rc"
  }
  grep -F 'changed since discovery' "$err" >/dev/null ||
    fail "a checkout changed after discovery was not reported: $(cat "$err")"
  grep -F 'branch changed from merged-topic to detached' "$err" >/dev/null ||
    fail "the branch change was not described: $(cat "$err")"
  [[ -e "$kept" ]] || fail "worktree that changed after the listing was removed"
  [[ "$(git -C "$kept" rev-parse --abbrev-ref HEAD)" == "HEAD" ]] ||
    fail "kept worktree is no longer detached"
  [[ ! -e "$other" ]] || fail "a worktree that did not change was kept"
}

# A missing, prunable detached worktree whose tip is unmerged is marked
# UNMERGED in dry run, pinned under refs/cleanup-backups/ before its
# registration is pruned on --confirm, and restorable after git gc --prune=now.
# A clean missing worktree in the same run is still pruned.
missing_detached_worktree_unmerged_tip_is_pinned_before_pruning() {
  local repo="$tmp_real/missing-detached-repo"
  local missing_detached="$tmp_real/missing-detached-wt"
  local missing_merged="$tmp_real/missing-merged-wt"
  local restored="$tmp_real/missing-detached-restored"
  local out="$tmp/missing-detached-out"
  local err="$tmp/missing-detached-err"
  local dry_out="$tmp/missing-detached-dry-out"
  local dry_err="$tmp/missing-detached-dry-err"
  local detached_tip detached_gitdir merged_gitdir before_refs before_worktrees
  local line rest pair ref sha registered

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch merged-gone
  git -C "$repo" worktree add -q "$missing_merged" merged-gone
  git -C "$repo" worktree add -q --detach "$missing_detached" main
  printf 'detached work\n' >"$missing_detached/detached.txt"
  git -C "$missing_detached" add detached.txt
  git -C "$missing_detached" commit -q -m 'unmerged missing detached'
  detached_tip=$(git -C "$missing_detached" rev-parse HEAD)
  detached_gitdir=$(git -C "$missing_detached" rev-parse --absolute-git-dir)
  merged_gitdir=$(git -C "$missing_merged" rev-parse --absolute-git-dir)

  rm -rf "$missing_detached" "$missing_merged"

  before_refs=$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')
  before_worktrees=$(git -C "$repo" worktree list --porcelain)
  if ! (cd "$repo" && TMPDIR="$tmp" bash "$script") >"$dry_out" 2>"$dry_err"; then
    cat "$dry_err" >&2
    fail "dry run for missing detached worktree failed"
  fi
  grep -F -- "$missing_detached  branch=detached  [MISSING, PRUNABLE, UNMERGED]" \
    "$dry_out" >/dev/null ||
    fail "dry run did not mark missing detached worktree UNMERGED: $(cat "$dry_out")"
  grep -F -- "$missing_merged  branch=merged-gone  [MISSING, PRUNABLE]" "$dry_out" >/dev/null ||
    fail "dry run did not mark clean missing worktree PRUNABLE: $(cat "$dry_out")"
  [[ "$before_refs" == "$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')" ]] ||
    fail "dry run changed refs for missing detached worktree"
  [[ "$before_worktrees" == "$(git -C "$repo" worktree list --porcelain)" ]] ||
    fail "dry run changed worktree registrations for missing detached worktree"

  if ! (cd "$repo" && TMPDIR="$tmp" bash "$script" --confirm) >"$out" 2>"$err"; then
    cat "$err" >&2
    cat "$out" >&2
    fail "confirm for missing detached worktree failed"
  fi
  line=$(grep -F 'Preserved unmerged tip:' "$out" | grep -F "$missing_detached" | head -n 1)
  [[ -n "$line" ]] || fail "missing detached worktree tip was not reported preserved: $(cat "$out")"
  rest=${line#Preserved unmerged tip: }
  pair=${rest%% (*}
  ref=${pair% *}
  sha=${pair##* }
  [[ "$ref" == refs/cleanup-backups/*/detached/* ]] ||
    fail "reported ref is not under refs/cleanup-backups/*/detached/: $ref"
  [[ "$sha" == "$detached_tip" ]] ||
    fail "reported sha $sha does not match missing detached tip $detached_tip"
  grep -F 'Unmerged tips preserved under: refs/cleanup-backups/' "$out" >/dev/null ||
    fail "backup namespace was not reported for missing detached worktree: $(cat "$out")"

  [[ ! -e "$detached_gitdir" ]] ||
    fail "missing detached worktree gitdir was not pruned: $detached_gitdir"
  [[ ! -e "$merged_gitdir" ]] ||
    fail "clean missing worktree gitdir was not pruned: $merged_gitdir"
  registered=$(git -C "$repo" worktree list --porcelain)
  if printf '%s\n' "$registered" | grep -Fx -- "worktree $missing_detached" >/dev/null; then
    fail "missing detached worktree remained registered after confirm"
  fi
  if printf '%s\n' "$registered" | grep -Fx -- "worktree $missing_merged" >/dev/null; then
    fail "clean missing worktree remained registered after confirm"
  fi

  git -C "$repo" reflog expire --expire=now --all
  git -C "$repo" gc -q --prune=now
  [[ "$(git -C "$repo" rev-parse "${ref}^{commit}")" == "$detached_tip" ]] ||
    fail "missing detached backup ref did not survive git gc --prune=now"
  [[ "$(git -C "$repo" log -1 --format=%s "$ref")" == "unmerged missing detached" ]] ||
    fail "missing detached backup ref does not point at the unmerged commit"
  git -C "$repo" branch restored-missing-detached "$ref"
  git -C "$repo" worktree add -q "$restored" restored-missing-detached
  [[ "$(cat "$restored/detached.txt")" == "detached work" ]] ||
    fail "file restored from missing detached backup ref differs"
}

# When pinning a missing detached worktree's unmerged tip fails, its
# registration and gitdir are kept and reported, while a clean missing worktree
# is still pruned.
missing_detached_worktree_is_kept_when_pin_fails() {
  local repo="$tmp_real/pin-fail-repo"
  local missing_detached="$tmp_real/pin-fail-detached-wt"
  local missing_merged="$tmp_real/pin-fail-merged-wt"
  local out="$tmp/pin-fail-out"
  local err="$tmp/pin-fail-err"
  local detached_tip detached_gitdir merged_gitdir held_tip registered rc=0

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch merged-gone
  git -C "$repo" worktree add -q "$missing_merged" merged-gone
  git -C "$repo" worktree add -q --detach "$missing_detached" main
  printf 'unpinnable work\n' >"$missing_detached/unpinnable.txt"
  git -C "$missing_detached" add unpinnable.txt
  git -C "$missing_detached" commit -q -m 'unpinnable missing detached'
  detached_tip=$(git -C "$missing_detached" rev-parse HEAD)
  detached_gitdir=$(git -C "$missing_detached" rev-parse --absolute-git-dir)
  merged_gitdir=$(git -C "$missing_merged" rev-parse --absolute-git-dir)

  rm -rf "$missing_detached" "$missing_merged"
  printf 'not a directory\n' >"$repo/.git/refs/cleanup-backups"

  set +e
  (cd "$repo" && TMPDIR="$tmp" bash "$script" --confirm) >"$out" 2>"$err"
  rc=$?
  set -e

  [[ "$rc" -eq 1 ]] || {
    cat "$err" >&2
    cat "$out" >&2
    fail "pin-failure confirm exited $rc, expected 1"
  }
  grep -F 'failed to pin unmerged tip' "$err" >/dev/null ||
    fail "pin failure was not reported on stderr: $(cat "$err")"
  grep -F -- "$missing_detached" "$err" >/dev/null ||
    fail "kept missing detached worktree was not named on stderr: $(cat "$err")"
  if grep -F 'Preserved unmerged tip:' "$out" >/dev/null; then
    fail "tip was reported preserved despite pin failure: $(cat "$out")"
  fi
  [[ -d "$detached_gitdir" ]] ||
    fail "missing detached worktree gitdir was pruned despite pin failure"
  held_tip=$(git --git-dir="$detached_gitdir" rev-parse --verify "HEAD^{commit}")
  [[ "$held_tip" == "$detached_tip" ]] ||
    fail "kept missing detached worktree HEAD no longer resolves to the commit"
  [[ ! -e "$merged_gitdir" ]] ||
    fail "clean missing worktree was not pruned when another pin failed"
  registered=$(git -C "$repo" worktree list --porcelain)
  printf '%s\n' "$registered" | grep -Fx -- "worktree $missing_detached" >/dev/null ||
    fail "kept missing detached worktree is no longer registered"
  if printf '%s\n' "$registered" | grep -Fx -- "worktree $missing_merged" >/dev/null; then
    fail "clean missing worktree remained registered after confirm"
  fi
}

# A selected worktree that contains the invoking checkout under an ignored
# directory is marked CONTAINS_INVOKING on dry run and kept on --confirm while
# an unrelated selected worktree is still removed.
nested_invoking_checkout_keeps_outer_worktree() {
  local repo="$tmp_real/nested-invoking-repo"
  local outer="$tmp_real/nested-invoking-outer"
  local invoking="$outer/ig/invoking"
  local other="$tmp_real/nested-invoking-other"
  local dry_out="$tmp/nested-invoking-dry-out"
  local dry_err="$tmp/nested-invoking-dry-err"
  local out="$tmp/nested-invoking-out"
  local err="$tmp/nested-invoking-err"
  local invoking_gitdir before_refs before_worktrees outer_line registered rc=0

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch other-topic
  printf 'ig/\n' >"$repo/.git/info/exclude"
  git -C "$repo" worktree add -q --detach "$outer" refs/heads/agent-main
  git -C "$repo" worktree add -q -b nested-invoking "$invoking" refs/heads/agent-main
  git -C "$repo" worktree add -q "$other" other-topic
  printf 'keep invoking\n' >"$invoking/keep.txt"
  invoking_gitdir=$(git -C "$invoking" rev-parse --absolute-git-dir)

  before_refs=$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')
  before_worktrees=$(git -C "$repo" worktree list --porcelain)
  if ! (cd "$invoking" && TMPDIR="$tmp" bash "$script") >"$dry_out" 2>"$dry_err"; then
    cat "$dry_err" >&2
    fail "dry run for nested invoking checkout failed"
  fi
  outer_line=$(grep -F -- "  $outer  " "$dry_out" | head -n 1 || true)
  [[ -n "$outer_line" ]] ||
    fail "dry run did not list outer worktree containing invoking checkout: $(cat "$dry_out")"
  printf '%s\n' "$outer_line" | grep -F 'CONTAINS_INVOKING' >/dev/null ||
    fail "dry run did not mark outer worktree CONTAINS_INVOKING: $outer_line"
  if printf '%s\n' "$outer_line" | grep -F '[clean]' >/dev/null; then
    fail "dry run marked outer worktree containing invoking checkout [clean]: $outer_line"
  fi
  [[ "$before_refs" == "$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')" ]] ||
    fail "dry run changed refs for nested invoking checkout"
  [[ "$before_worktrees" == "$(git -C "$repo" worktree list --porcelain)" ]] ||
    fail "dry run changed worktree registrations for nested invoking checkout"
  [[ "$(cat "$invoking/keep.txt")" == 'keep invoking' ]] ||
    fail "dry run changed nested invoking checkout content"

  set +e
  (cd "$invoking" && TMPDIR="$tmp" bash "$script" --confirm) >"$out" 2>"$err"
  rc=$?
  set -e

  [[ "$rc" -eq 1 ]] || {
    cat "$err" >&2
    cat "$out" >&2
    fail "nested invoking confirm exited $rc, expected 1"
  }
  grep -F -- "contains invoking worktree $invoking" "$err" >/dev/null ||
    fail "nested invoking reason was not reported on stderr: $(cat "$err")"
  grep -F -- "keeping: $outer" "$err" >/dev/null ||
    fail "outer worktree was not reported kept on stderr: $(cat "$err")"
  [[ -d "$outer" ]] || fail "outer worktree containing invoking checkout was deleted"
  [[ -d "$invoking" ]] || fail "nested invoking checkout was deleted"
  [[ -d "$invoking_gitdir" ]] || fail "nested invoking admin gitdir was pruned"
  [[ "$(cat "$invoking/keep.txt")" == 'keep invoking' ]] ||
    fail "nested invoking checkout content changed"
  git -C "$repo" show-ref --verify --quiet refs/heads/nested-invoking ||
    fail "nested invoking branch was deleted"
  registered=$(git -C "$repo" worktree list --porcelain)
  printf '%s\n' "$registered" | grep -Fx -- "worktree $outer" >/dev/null ||
    fail "outer worktree is no longer registered"
  printf '%s\n' "$registered" | grep -Fx -- "worktree $invoking" >/dev/null ||
    fail "nested invoking worktree is no longer registered"
  [[ ! -e "$other" ]] || fail "unrelated worktree was kept in nested invoking scenario"
  if git -C "$repo" show-ref --verify --quiet refs/heads/other-topic; then
    fail "unrelated branch survived in nested invoking scenario"
  fi
}

# A selected worktree that contains an agent-main checkout under an ignored
# directory is marked CONTAINS_PROTECTED on dry run and kept on --confirm while
# an unrelated selected worktree is still removed.
nested_agent_main_checkout_keeps_outer_worktree() {
  local repo="$tmp_real/nested-protected-repo"
  local outer="$tmp_real/nested-protected-outer"
  local protected="$outer/ig/protected"
  local other="$tmp_real/nested-protected-other"
  local dry_out="$tmp/nested-protected-dry-out"
  local dry_err="$tmp/nested-protected-dry-err"
  local out="$tmp/nested-protected-out"
  local err="$tmp/nested-protected-err"
  local protected_gitdir before_refs before_worktrees outer_line registered rc=0

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch other-topic
  printf 'ig/\n' >"$repo/.git/info/exclude"
  git -C "$repo" worktree add -q --detach "$outer" refs/heads/agent-main
  git -C "$repo" worktree add -q "$protected" agent-main
  git -C "$repo" worktree add -q "$other" other-topic
  printf 'keep protected\n' >"$protected/keep.txt"
  protected_gitdir=$(git -C "$protected" rev-parse --absolute-git-dir)

  before_refs=$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')
  before_worktrees=$(git -C "$repo" worktree list --porcelain)
  if ! (cd "$repo" && TMPDIR="$tmp" bash "$script") >"$dry_out" 2>"$dry_err"; then
    cat "$dry_err" >&2
    fail "dry run for nested agent-main checkout failed"
  fi
  outer_line=$(grep -F -- "  $outer  " "$dry_out" | head -n 1 || true)
  [[ -n "$outer_line" ]] ||
    fail "dry run did not list outer worktree containing agent-main checkout: $(cat "$dry_out")"
  printf '%s\n' "$outer_line" | grep -F 'CONTAINS_PROTECTED' >/dev/null ||
    fail "dry run did not mark outer worktree CONTAINS_PROTECTED: $outer_line"
  if printf '%s\n' "$outer_line" | grep -F '[clean]' >/dev/null; then
    fail "dry run marked outer worktree containing agent-main checkout [clean]: $outer_line"
  fi
  [[ "$before_refs" == "$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')" ]] ||
    fail "dry run changed refs for nested agent-main checkout"
  [[ "$before_worktrees" == "$(git -C "$repo" worktree list --porcelain)" ]] ||
    fail "dry run changed worktree registrations for nested agent-main checkout"
  [[ "$(cat "$protected/keep.txt")" == 'keep protected' ]] ||
    fail "dry run changed nested agent-main checkout content"

  set +e
  (cd "$repo" && TMPDIR="$tmp" bash "$script" --confirm) >"$out" 2>"$err"
  rc=$?
  set -e

  [[ "$rc" -eq 1 ]] || {
    cat "$err" >&2
    cat "$out" >&2
    fail "nested agent-main confirm exited $rc, expected 1"
  }
  grep -F -- "contains protected worktree $protected" "$err" >/dev/null ||
    fail "nested agent-main reason was not reported on stderr: $(cat "$err")"
  grep -F -- "keeping: $outer" "$err" >/dev/null ||
    fail "outer worktree was not reported kept on stderr: $(cat "$err")"
  [[ -d "$outer" ]] || fail "outer worktree containing agent-main checkout was deleted"
  [[ -d "$protected" ]] || fail "nested agent-main checkout was deleted"
  [[ -d "$protected_gitdir" ]] || fail "nested agent-main admin gitdir was pruned"
  [[ "$(cat "$protected/keep.txt")" == 'keep protected' ]] ||
    fail "nested agent-main checkout content changed"
  [[ "$(git -C "$protected" symbolic-ref HEAD)" == 'refs/heads/agent-main' ]] ||
    fail "nested agent-main checkout is no longer on refs/heads/agent-main"
  registered=$(git -C "$repo" worktree list --porcelain)
  printf '%s\n' "$registered" | grep -Fx -- "worktree $outer" >/dev/null ||
    fail "outer worktree is no longer registered"
  printf '%s\n' "$registered" | grep -Fx -- "worktree $protected" >/dev/null ||
    fail "nested agent-main worktree is no longer registered"
  [[ ! -e "$other" ]] || fail "unrelated worktree was kept in nested agent-main scenario"
  if git -C "$repo" show-ref --verify --quiet refs/heads/other-topic; then
    fail "unrelated branch survived in nested agent-main scenario"
  fi
}

# A selected worktree that contains a locked selected worktree under an ignored
# directory is marked CONTAINS_KEPT on dry run (with the nested checkout marked
# LOCKED) and kept on --confirm while an unrelated selected worktree is still
# removed.
nested_locked_worktree_keeps_outer_worktree() {
  local repo="$tmp_real/nested-locked-repo"
  local outer="$tmp_real/nested-locked-outer"
  local nested="$outer/ig/locked"
  local other="$tmp_real/nested-locked-other"
  local dry_out="$tmp/nested-locked-dry-out"
  local dry_err="$tmp/nested-locked-dry-err"
  local out="$tmp/nested-locked-out"
  local err="$tmp/nested-locked-err"
  local nested_gitdir before_refs before_worktrees outer_line nested_line
  local registered rc=0

  git init -q -b main "$repo"
  printf 'base\n' >"$repo/tracked.txt"
  git -C "$repo" add tracked.txt
  git -C "$repo" commit -q -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch outer-topic
  git -C "$repo" branch nested-locked
  git -C "$repo" branch other-topic
  printf 'ig/\n' >"$repo/.git/info/exclude"
  git -C "$repo" worktree add -q "$outer" outer-topic
  git -C "$repo" worktree add -q "$nested" nested-locked
  git -C "$repo" worktree add -q "$other" other-topic
  printf 'staged edit\n' >"$nested/staged.txt"
  git -C "$nested" add staged.txt
  printf 'working edit\n' >"$nested/tracked.txt"
  git -C "$repo" worktree lock --reason 'keep locked' "$nested"
  nested_gitdir=$(git -C "$nested" rev-parse --absolute-git-dir)

  before_refs=$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')
  before_worktrees=$(git -C "$repo" worktree list --porcelain)
  if ! (cd "$repo" && TMPDIR="$tmp" bash "$script") >"$dry_out" 2>"$dry_err"; then
    cat "$dry_err" >&2
    fail "dry run for nested locked worktree failed"
  fi
  outer_line=$(grep -F -- "  $outer  " "$dry_out" | head -n 1 || true)
  [[ -n "$outer_line" ]] ||
    fail "dry run did not list outer worktree containing locked worktree: $(cat "$dry_out")"
  printf '%s\n' "$outer_line" | grep -F 'CONTAINS_KEPT' >/dev/null ||
    fail "dry run did not mark outer worktree CONTAINS_KEPT: $outer_line"
  if printf '%s\n' "$outer_line" | grep -F '[clean]' >/dev/null; then
    fail "dry run marked outer worktree containing locked worktree [clean]: $outer_line"
  fi
  nested_line=$(grep -F -- "  $nested  " "$dry_out" | head -n 1 || true)
  [[ -n "$nested_line" ]] ||
    fail "dry run did not list nested locked worktree: $(cat "$dry_out")"
  printf '%s\n' "$nested_line" | grep -F 'LOCKED' >/dev/null ||
    fail "dry run did not mark nested locked worktree LOCKED: $nested_line"
  [[ "$before_refs" == "$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')" ]] ||
    fail "dry run changed refs for nested locked worktree"
  [[ "$before_worktrees" == "$(git -C "$repo" worktree list --porcelain)" ]] ||
    fail "dry run changed worktree registrations for nested locked worktree"
  [[ "$(cat "$nested/tracked.txt")" == 'working edit' ]] ||
    fail "dry run changed nested locked worktree content"
  [[ "$(git -C "$nested" diff --cached --name-only)" == 'staged.txt' ]] ||
    fail "dry run changed nested locked worktree staged state"

  set +e
  (cd "$repo" && TMPDIR="$tmp" bash "$script" --confirm) >"$out" 2>"$err"
  rc=$?
  set -e

  [[ "$rc" -eq 1 ]] || {
    cat "$err" >&2
    cat "$out" >&2
    fail "nested locked confirm exited $rc, expected 1"
  }
  grep -F -- "worktree is locked; keeping: $nested" "$err" >/dev/null ||
    fail "nested locked worktree was not reported kept on stderr: $(cat "$err")"
  grep -F -- "contains registered worktree $nested" "$err" >/dev/null ||
    fail "nested locked containment reason was not reported on stderr: $(cat "$err")"
  grep -F -- "keeping: $outer" "$err" >/dev/null ||
    fail "outer worktree was not reported kept on stderr: $(cat "$err")"
  if grep -F 'Saved ' "$out" >/dev/null; then
    fail "kept nested locked worktrees unexpectedly wrote backups: $(cat "$out")"
  fi
  [[ -d "$outer" ]] || fail "outer worktree containing locked worktree was deleted"
  [[ -d "$nested" ]] || fail "nested locked worktree was deleted"
  [[ -d "$nested_gitdir" ]] || fail "nested locked admin gitdir was pruned"
  [[ "$(cat "$nested/tracked.txt")" == 'working edit' ]] ||
    fail "nested locked worktree working edit changed"
  [[ "$(cat "$nested/staged.txt")" == 'staged edit' ]] ||
    fail "nested locked worktree staged file changed"
  [[ "$(git -C "$nested" diff --cached --name-only)" == 'staged.txt' ]] ||
    fail "nested locked worktree staged state changed"
  git -C "$repo" show-ref --verify --quiet refs/heads/outer-topic ||
    fail "outer branch was deleted in nested locked scenario"
  git -C "$repo" show-ref --verify --quiet refs/heads/nested-locked ||
    fail "nested locked branch was deleted"
  registered=$(git -C "$repo" worktree list --porcelain)
  printf '%s\n' "$registered" | grep -Fx -- "worktree $outer" >/dev/null ||
    fail "outer worktree is no longer registered in nested locked scenario"
  printf '%s\n' "$registered" | grep -Fx -- "worktree $nested" >/dev/null ||
    fail "nested locked worktree is no longer registered"
  [[ ! -e "$other" ]] || fail "unrelated worktree was kept in nested locked scenario"
  if git -C "$repo" show-ref --verify --quiet refs/heads/other-topic; then
    fail "unrelated branch survived in nested locked scenario"
  fi
}

# A selected worktree that contains a selected worktree with assume-unchanged
# hidden edits under an ignored directory is marked CONTAINS_KEPT on dry run
# (with the nested checkout marked HIDDEN_EDITS) and kept on --confirm while an
# unrelated selected worktree is still removed.
nested_hidden_edits_worktree_keeps_outer_worktree() {
  local repo="$tmp_real/nested-hidden-repo"
  local outer="$tmp_real/nested-hidden-outer"
  local nested="$outer/ig/hidden"
  local other="$tmp_real/nested-hidden-other"
  local dry_out="$tmp/nested-hidden-dry-out"
  local dry_err="$tmp/nested-hidden-dry-err"
  local out="$tmp/nested-hidden-out"
  local err="$tmp/nested-hidden-err"
  local nested_gitdir before_refs before_worktrees outer_line nested_line
  local registered rc=0

  git init -q -b main "$repo"
  printf 'base\n' >"$repo/secret.txt"
  git -C "$repo" add secret.txt
  git -C "$repo" commit -q -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch outer-topic
  git -C "$repo" branch nested-hidden
  git -C "$repo" branch other-topic
  printf 'ig/\n' >"$repo/.git/info/exclude"
  git -C "$repo" worktree add -q "$outer" outer-topic
  git -C "$repo" worktree add -q "$nested" nested-hidden
  git -C "$repo" worktree add -q "$other" other-topic
  git -C "$nested" update-index --assume-unchanged secret.txt
  printf 'hidden edit\n' >"$nested/secret.txt"
  nested_gitdir=$(git -C "$nested" rev-parse --absolute-git-dir)

  before_refs=$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')
  before_worktrees=$(git -C "$repo" worktree list --porcelain)
  if ! (cd "$repo" && TMPDIR="$tmp" bash "$script") >"$dry_out" 2>"$dry_err"; then
    cat "$dry_err" >&2
    fail "dry run for nested hidden-edits worktree failed"
  fi
  outer_line=$(grep -F -- "  $outer  " "$dry_out" | head -n 1 || true)
  [[ -n "$outer_line" ]] ||
    fail "dry run did not list outer worktree containing hidden-edits worktree: $(cat "$dry_out")"
  printf '%s\n' "$outer_line" | grep -F 'CONTAINS_KEPT' >/dev/null ||
    fail "dry run did not mark outer worktree CONTAINS_KEPT: $outer_line"
  if printf '%s\n' "$outer_line" | grep -F '[clean]' >/dev/null; then
    fail "dry run marked outer worktree containing hidden-edits worktree [clean]: $outer_line"
  fi
  nested_line=$(grep -F -- "  $nested  " "$dry_out" | head -n 1 || true)
  [[ -n "$nested_line" ]] ||
    fail "dry run did not list nested hidden-edits worktree: $(cat "$dry_out")"
  printf '%s\n' "$nested_line" | grep -F 'HIDDEN_EDITS' >/dev/null ||
    fail "dry run did not mark nested hidden-edits worktree HIDDEN_EDITS: $nested_line"
  [[ "$before_refs" == "$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')" ]] ||
    fail "dry run changed refs for nested hidden-edits worktree"
  [[ "$before_worktrees" == "$(git -C "$repo" worktree list --porcelain)" ]] ||
    fail "dry run changed worktree registrations for nested hidden-edits worktree"
  [[ "$(cat "$nested/secret.txt")" == 'hidden edit' ]] ||
    fail "dry run changed nested hidden-edits worktree content"

  set +e
  (cd "$repo" && TMPDIR="$tmp" bash "$script" --confirm) >"$out" 2>"$err"
  rc=$?
  set -e

  [[ "$rc" -eq 1 ]] || {
    cat "$err" >&2
    cat "$out" >&2
    fail "nested hidden-edits confirm exited $rc, expected 1"
  }
  grep -F -- "keeping worktree for hidden edit (skip-worktree/assume-unchanged): $nested/secret.txt" \
    "$err" >/dev/null ||
    fail "nested hidden-edits worktree was not reported kept on stderr: $(cat "$err")"
  grep -F -- "contains registered worktree $nested" "$err" >/dev/null ||
    fail "nested hidden-edits containment reason was not reported on stderr: $(cat "$err")"
  grep -F -- "keeping: $outer" "$err" >/dev/null ||
    fail "outer worktree was not reported kept on stderr: $(cat "$err")"
  if grep -F 'Saved ' "$out" >/dev/null; then
    fail "kept nested hidden-edits worktrees unexpectedly wrote backups: $(cat "$out")"
  fi
  [[ -d "$outer" ]] || fail "outer worktree containing hidden-edits worktree was deleted"
  [[ -d "$nested" ]] || fail "nested hidden-edits worktree was deleted"
  [[ -d "$nested_gitdir" ]] || fail "nested hidden-edits admin gitdir was pruned"
  [[ "$(cat "$nested/secret.txt")" == 'hidden edit' ]] ||
    fail "nested hidden-edits worktree content changed"
  git -C "$repo" show-ref --verify --quiet refs/heads/outer-topic ||
    fail "outer branch was deleted in nested hidden-edits scenario"
  git -C "$repo" show-ref --verify --quiet refs/heads/nested-hidden ||
    fail "nested hidden-edits branch was deleted"
  registered=$(git -C "$repo" worktree list --porcelain)
  printf '%s\n' "$registered" | grep -Fx -- "worktree $outer" >/dev/null ||
    fail "outer worktree is no longer registered in nested hidden-edits scenario"
  printf '%s\n' "$registered" | grep -Fx -- "worktree $nested" >/dev/null ||
    fail "nested hidden-edits worktree is no longer registered"
  [[ ! -e "$other" ]] || fail "unrelated worktree was kept in nested hidden-edits scenario"
  if git -C "$repo" show-ref --verify --quiet refs/heads/other-topic; then
    fail "unrelated branch survived in nested hidden-edits scenario"
  fi
}

# A selected worktree that contains a selected worktree holding an untracked
# symlink to a directory under an ignored directory is marked UNSAVABLE on dry
# run, which marks the outer worktree CONTAINS_KEPT and its contained branch
# IN_KEPT_WORKTREE. --confirm keeps both (a patch cannot capture a symlink to a
# directory) and removes an unrelated selected worktree.
nested_unsavable_symlink_keeps_outer_worktree() {
  local repo="$tmp_real/nested-symlink-repo"
  local outer="$tmp_real/nested-symlink-outer"
  local nested="$outer/ig/linked"
  local other="$tmp_real/nested-symlink-other"
  local target="$tmp_real/nested-symlink-target"
  local dry_out="$tmp/nested-symlink-dry-out"
  local dry_err="$tmp/nested-symlink-dry-err"
  local out="$tmp/nested-symlink-out"
  local err="$tmp/nested-symlink-err"
  local nested_gitdir before_refs before_worktrees outer_line nested_line branch_line
  local registered rc=0

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch outer-topic
  git -C "$repo" branch nested-symlink
  git -C "$repo" branch other-topic
  printf 'ig/\n' >"$repo/.git/info/exclude"
  git -C "$repo" worktree add -q "$outer" outer-topic
  git -C "$repo" worktree add -q "$nested" nested-symlink
  git -C "$repo" worktree add -q "$other" other-topic
  mkdir -p "$target"
  ln -s "$target" "$nested/linked"
  nested_gitdir=$(git -C "$nested" rev-parse --absolute-git-dir)

  before_refs=$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')
  before_worktrees=$(git -C "$repo" worktree list --porcelain)
  if ! (cd "$repo" && TMPDIR="$tmp" bash "$script") >"$dry_out" 2>"$dry_err"; then
    cat "$dry_err" >&2
    fail "dry run for nested symlink worktree failed"
  fi
  outer_line=$(grep -F -- "  $outer  " "$dry_out" | head -n 1 || true)
  [[ -n "$outer_line" ]] ||
    fail "dry run did not list outer worktree containing symlink worktree: $(cat "$dry_out")"
  printf '%s\n' "$outer_line" | grep -F 'CONTAINS_KEPT' >/dev/null ||
    fail "dry run did not mark outer worktree CONTAINS_KEPT: $outer_line"
  if printf '%s\n' "$outer_line" | grep -F '[clean]' >/dev/null; then
    fail "dry run marked outer worktree containing symlink worktree [clean]: $outer_line"
  fi
  nested_line=$(grep -F -- "  $nested  " "$dry_out" | head -n 1 || true)
  [[ -n "$nested_line" ]] ||
    fail "dry run did not list nested symlink worktree: $(cat "$dry_out")"
  printf '%s\n' "$nested_line" | grep -F 'UNSAVABLE' >/dev/null ||
    fail "dry run did not mark nested symlink worktree UNSAVABLE: $nested_line"
  branch_line=$(grep -F -- "  nested-symlink  [" "$dry_out" | head -n 1 || true)
  printf '%s\n' "$branch_line" | grep -F 'IN_KEPT_WORKTREE' >/dev/null ||
    fail "dry run did not mark branch nested-symlink IN_KEPT_WORKTREE: $branch_line"
  [[ "$before_refs" == "$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')" ]] ||
    fail "dry run changed refs for nested symlink worktree"
  [[ "$before_worktrees" == "$(git -C "$repo" worktree list --porcelain)" ]] ||
    fail "dry run changed worktree registrations for nested symlink worktree"
  [[ -L "$nested/linked" ]] || fail "dry run changed nested symlink worktree content"

  set +e
  (cd "$repo" && TMPDIR="$tmp" bash "$script" --confirm) >"$out" 2>"$err"
  rc=$?
  set -e

  [[ "$rc" -eq 1 ]] || {
    cat "$err" >&2
    cat "$out" >&2
    fail "nested symlink confirm exited $rc, expected 1"
  }
  grep -F -- "cannot capture untracked directory (or symlink to one) as patch: $nested/linked" "$err" \
    >/dev/null || fail "nested symlink was not reported uncapturable on stderr: $(cat "$err")"
  grep -F -- "keeping dirty worktree: $nested" "$err" >/dev/null ||
    fail "nested symlink worktree was not reported kept on stderr: $(cat "$err")"
  grep -F -- "contains registered worktree $nested" "$err" >/dev/null ||
    fail "nested symlink containment reason was not reported on stderr: $(cat "$err")"
  grep -F -- "keeping: $outer" "$err" >/dev/null ||
    fail "outer worktree was not reported kept on stderr: $(cat "$err")"
  if grep -F 'Saved ' "$out" >/dev/null; then
    fail "kept nested symlink worktrees unexpectedly wrote backups: $(cat "$out")"
  fi
  [[ -d "$outer" ]] || fail "outer worktree containing symlink worktree was deleted"
  [[ -d "$nested" ]] || fail "nested symlink worktree was deleted"
  [[ -d "$nested_gitdir" ]] || fail "nested symlink admin gitdir was pruned"
  [[ -L "$nested/linked" && -d "$target" ]] || fail "nested symlink or its target changed"
  git -C "$repo" show-ref --verify --quiet refs/heads/outer-topic ||
    fail "outer branch was deleted in nested symlink scenario"
  git -C "$repo" show-ref --verify --quiet refs/heads/nested-symlink ||
    fail "nested symlink branch was deleted"
  registered=$(git -C "$repo" worktree list --porcelain)
  printf '%s\n' "$registered" | grep -Fx -- "worktree $outer" >/dev/null ||
    fail "outer worktree is no longer registered in nested symlink scenario"
  printf '%s\n' "$registered" | grep -Fx -- "worktree $nested" >/dev/null ||
    fail "nested symlink worktree is no longer registered"
  [[ ! -e "$other" ]] || fail "unrelated worktree was kept in nested symlink scenario"
  if git -C "$repo" show-ref --verify --quiet refs/heads/other-topic; then
    fail "unrelated branch survived in nested symlink scenario"
  fi
}

# A selected worktree that contains a selected worktree whose ignored files
# exceed CLEANUP_BRANCHES_IGNORED_MAX_BYTES under an ignored directory is marked
# UNSAVABLE on dry run, which marks the outer worktree CONTAINS_KEPT. --confirm
# keeps both (their .ignored.tar would be over the cap) and removes an unrelated
# selected worktree.
nested_oversized_ignored_keeps_outer_worktree() {
  local repo="$tmp_real/nested-oversized-repo"
  local outer="$tmp_real/nested-oversized-outer"
  local nested="$outer/ig/oversized"
  local other="$tmp_real/nested-oversized-other"
  local dry_out="$tmp/nested-oversized-dry-out"
  local dry_err="$tmp/nested-oversized-dry-err"
  local out="$tmp/nested-oversized-out"
  local err="$tmp/nested-oversized-err"
  local nested_gitdir before_refs before_worktrees outer_line nested_line branch_line
  local registered rc=0

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch outer-topic
  git -C "$repo" branch nested-oversized
  git -C "$repo" branch other-topic
  printf 'ig/\n' >"$repo/.git/info/exclude"
  git -C "$repo" worktree add -q "$outer" outer-topic
  git -C "$repo" worktree add -q "$nested" nested-oversized
  git -C "$repo" worktree add -q "$other" other-topic
  mkdir -p "$nested/ig"
  dd if=/dev/zero of="$nested/ig/large.bin" bs=20000 count=1 2>/dev/null
  nested_gitdir=$(git -C "$nested" rev-parse --absolute-git-dir)

  before_refs=$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')
  before_worktrees=$(git -C "$repo" worktree list --porcelain)
  if ! (cd "$repo" && TMPDIR="$tmp" CLEANUP_BRANCHES_IGNORED_MAX_BYTES=15000 bash "$script") \
    >"$dry_out" 2>"$dry_err"; then
    cat "$dry_err" >&2
    fail "dry run for nested oversized worktree failed"
  fi
  outer_line=$(grep -F -- "  $outer  " "$dry_out" | head -n 1 || true)
  [[ -n "$outer_line" ]] ||
    fail "dry run did not list outer worktree containing oversized worktree: $(cat "$dry_out")"
  printf '%s\n' "$outer_line" | grep -F 'CONTAINS_KEPT' >/dev/null ||
    fail "dry run did not mark outer worktree CONTAINS_KEPT: $outer_line"
  if printf '%s\n' "$outer_line" | grep -F '[clean]' >/dev/null; then
    fail "dry run marked outer worktree containing oversized worktree [clean]: $outer_line"
  fi
  nested_line=$(grep -F -- "  $nested  " "$dry_out" | head -n 1 || true)
  [[ -n "$nested_line" ]] ||
    fail "dry run did not list nested oversized worktree: $(cat "$dry_out")"
  printf '%s\n' "$nested_line" | grep -F 'UNSAVABLE' >/dev/null ||
    fail "dry run did not mark nested oversized worktree UNSAVABLE: $nested_line"
  branch_line=$(grep -F -- "  nested-oversized  [" "$dry_out" | head -n 1 || true)
  printf '%s\n' "$branch_line" | grep -F 'IN_KEPT_WORKTREE' >/dev/null ||
    fail "dry run did not mark branch nested-oversized IN_KEPT_WORKTREE: $branch_line"
  [[ "$before_refs" == "$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')" ]] ||
    fail "dry run changed refs for nested oversized worktree"
  [[ "$before_worktrees" == "$(git -C "$repo" worktree list --porcelain)" ]] ||
    fail "dry run changed worktree registrations for nested oversized worktree"
  [[ -e "$nested/ig/large.bin" ]] || fail "dry run changed nested oversized worktree content"

  set +e
  (cd "$repo" && TMPDIR="$tmp" CLEANUP_BRANCHES_IGNORED_MAX_BYTES=15000 bash "$script" --confirm) \
    >"$out" 2>"$err"
  rc=$?
  set -e

  [[ "$rc" -eq 1 ]] || {
    cat "$err" >&2
    cat "$out" >&2
    fail "nested oversized confirm exited $rc, expected 1"
  }
  grep -F -- 'the .ignored.tar holds over 15000 bytes' "$err" >/dev/null ||
    fail "nested oversized size limit was not reported: $(cat "$err")"
  grep -F -- "failed to save ignored files; keeping worktree: $nested" "$err" >/dev/null ||
    fail "nested oversized worktree was not reported kept on stderr: $(cat "$err")"
  grep -F -- "contains registered worktree $nested" "$err" >/dev/null ||
    fail "nested oversized containment reason was not reported on stderr: $(cat "$err")"
  grep -F -- "keeping: $outer" "$err" >/dev/null ||
    fail "outer worktree was not reported kept on stderr: $(cat "$err")"
  if grep -F 'Saved ' "$out" >/dev/null; then
    fail "kept nested oversized worktrees unexpectedly wrote backups: $(cat "$out")"
  fi
  [[ -d "$outer" ]] || fail "outer worktree containing oversized worktree was deleted"
  [[ -d "$nested" ]] || fail "nested oversized worktree was deleted"
  [[ -d "$nested_gitdir" ]] || fail "nested oversized admin gitdir was pruned"
  [[ -e "$nested/ig/large.bin" ]] || fail "nested oversized ignored file was deleted"
  git -C "$repo" show-ref --verify --quiet refs/heads/outer-topic ||
    fail "outer branch was deleted in nested oversized scenario"
  git -C "$repo" show-ref --verify --quiet refs/heads/nested-oversized ||
    fail "nested oversized branch was deleted"
  registered=$(git -C "$repo" worktree list --porcelain)
  printf '%s\n' "$registered" | grep -Fx -- "worktree $outer" >/dev/null ||
    fail "outer worktree is no longer registered in nested oversized scenario"
  printf '%s\n' "$registered" | grep -Fx -- "worktree $nested" >/dev/null ||
    fail "nested oversized worktree is no longer registered"
  [[ ! -e "$other" ]] || fail "unrelated worktree was kept in nested oversized scenario"
  if git -C "$repo" show-ref --verify --quiet refs/heads/other-topic; then
    fail "unrelated branch survived in nested oversized scenario"
  fi
}

# A dirty worktree holding intent-to-add (`git add -N`) entries alongside
# staged and working-tree edits (including an intent-to-add path deleted from
# disk), and one holding only an intent-to-add file, save non-conflicting
# `.staged.patch` and `.patch` files that restore cleanly with `git apply`.
intent_to_add_patches_restore_cleanly() {
  local repo="$tmp_real/ita-repo"
  local mixed="$tmp_real/ita-mixed"
  local solo="$tmp_real/ita-solo"
  local restored_mixed="$tmp_real/ita-restored-mixed"
  local restored_solo="$tmp_real/ita-restored-solo"
  local dry_out="$tmp/ita-dry-out"
  local dry_err="$tmp/ita-dry-err"
  local out="$tmp/ita-out"
  local err="$tmp/ita-err"
  local before_refs before_worktrees line path
  local mixed_staged="" mixed_patch="" solo_staged="" solo_patch=""

  git init -q -b main "$repo"
  printf 'hello\n' >"$repo/a.txt"
  printf 'world\n' >"$repo/b.txt"
  git -C "$repo" add a.txt b.txt
  git -C "$repo" commit -q -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch ita-mixed
  git -C "$repo" branch ita-solo
  git -C "$repo" worktree add -q "$mixed" ita-mixed
  git -C "$repo" worktree add -q "$solo" ita-solo

  printf 'staged change\n' >"$mixed/a.txt"
  git -C "$mixed" add a.txt
  printf 'wt change\n' >"$mixed/b.txt"
  printf 'ita content\n' >"$mixed/ita.txt"
  git -C "$mixed" add -N ita.txt
  printf 'gone content\n' >"$mixed/gone-ita.txt"
  git -C "$mixed" add -N gone-ita.txt
  rm "$mixed/gone-ita.txt"

  printf 'solo content\n' >"$solo/solo.txt"
  git -C "$solo" add -N solo.txt

  before_refs=$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')
  before_worktrees=$(git -C "$repo" worktree list --porcelain)
  if ! (cd "$repo" && TMPDIR="$tmp" bash "$script") >"$dry_out" 2>"$dry_err"; then
    cat "$dry_err" >&2
    fail "dry run for intent-to-add worktrees failed"
  fi
  grep -F -- "$mixed  branch=ita-mixed  [DIRTY]" "$dry_out" >/dev/null ||
    fail "dry run did not mark mixed intent-to-add worktree DIRTY: $(cat "$dry_out")"
  grep -F -- "$solo  branch=ita-solo  [DIRTY]" "$dry_out" >/dev/null ||
    fail "dry run did not mark solo intent-to-add worktree DIRTY: $(cat "$dry_out")"
  [[ "$before_refs" == "$(git -C "$repo" for-each-ref --format='%(refname) %(objectname)')" ]] ||
    fail "dry run changed refs for intent-to-add worktrees"
  [[ "$before_worktrees" == "$(git -C "$repo" worktree list --porcelain)" ]] ||
    fail "dry run changed worktree registrations for intent-to-add worktrees"

  if ! (cd "$repo" && TMPDIR="$tmp" bash "$script" --confirm) >"$out" 2>"$err"; then
    cat "$err" >&2
    cat "$out" >&2
    fail "confirm for intent-to-add worktrees failed"
  fi
  [[ ! -e "$mixed" && ! -e "$solo" ]] ||
    fail "intent-to-add worktrees survived confirm"

  while IFS= read -r line; do
    case "$line" in
      "Saved dirty worktree staged patch: "*)
        path=${line#Saved dirty worktree staged patch: }
        path=${path%% (*}
        case "$line" in
          *"branch: ita-mixed,"*) mixed_staged=$path ;;
          *"branch: ita-solo,"*) solo_staged=$path ;;
        esac
        ;;
      "Saved dirty worktree patch: "*)
        path=${line#Saved dirty worktree patch: }
        path=${path%% (*}
        case "$line" in
          *"branch: ita-mixed,"*) mixed_patch=$path ;;
          *"branch: ita-solo,"*) solo_patch=$path ;;
        esac
        ;;
    esac
  done <"$out"

  [[ -n "$mixed_staged" && -s "$mixed_staged" ]] ||
    fail "mixed intent-to-add worktree did not save a staged patch: $(cat "$out")"
  [[ -n "$mixed_patch" && -s "$mixed_patch" ]] ||
    fail "mixed intent-to-add worktree did not save a working-tree patch: $(cat "$out")"

  git -C "$repo" worktree add -q --detach "$restored_mixed" main
  if ! git -C "$restored_mixed" apply --index "$mixed_staged" >"$tmp/ita-apply-staged.err" 2>&1; then
    cat "$tmp/ita-apply-staged.err" >&2
    fail "git apply --index failed on mixed staged patch"
  fi
  if ! git -C "$restored_mixed" apply "$mixed_patch" >"$tmp/ita-apply-wt.err" 2>&1; then
    cat "$tmp/ita-apply-wt.err" >&2
    fail "git apply failed on mixed working-tree patch after staged patch"
  fi
  if grep -F -- 'ita.txt' "$mixed_staged" >/dev/null; then
    fail "mixed staged patch unexpectedly includes ita.txt: $(cat "$mixed_staged")"
  fi
  if grep -F -- 'gone-ita.txt' "$mixed_staged" >/dev/null; then
    fail "mixed staged patch unexpectedly includes gone-ita.txt: $(cat "$mixed_staged")"
  fi
  [[ "$(cat "$restored_mixed/a.txt")" == "staged change" ]] ||
    fail "restored staged edit in a.txt differs"
  [[ "$(git -C "$restored_mixed" diff --cached --name-only)" == "a.txt" ]] ||
    fail "restored index does not match staged edits only: $(git -C "$restored_mixed" diff --cached --name-only)"
  [[ -z "$(git -C "$restored_mixed" diff -- a.txt)" ]] ||
    fail "restored a.txt has unexpected unstaged diff"
  [[ "$(cat "$restored_mixed/b.txt")" == "wt change" ]] ||
    fail "restored working-tree edit in b.txt differs"
  [[ -z "$(git -C "$restored_mixed" diff --cached -- b.txt)" ]] ||
    fail "restored b.txt was unexpectedly staged"
  [[ "$(cat "$restored_mixed/ita.txt")" == "ita content" ]] ||
    fail "restored intent-to-add file ita.txt differs"
  [[ ! -e "$restored_mixed/gone-ita.txt" ]] ||
    fail "deleted intent-to-add file gone-ita.txt unexpectedly appeared on restore"

  [[ -z "$solo_staged" ]] ||
    fail "solo intent-to-add worktree unexpectedly saved a staged patch: $solo_staged"
  [[ -n "$solo_patch" && -s "$solo_patch" ]] ||
    fail "solo intent-to-add worktree did not save a working-tree patch: $(cat "$out")"
  git -C "$repo" worktree add -q --detach "$restored_solo" main
  if ! git -C "$restored_solo" apply "$solo_patch" >"$tmp/ita-apply-solo.err" 2>&1; then
    cat "$tmp/ita-apply-solo.err" >&2
    fail "git apply failed on solo intent-to-add patch"
  fi
  [[ "$(cat "$restored_solo/solo.txt")" == "solo content" ]] ||
    fail "restored solo intent-to-add file differs"
  [[ -z "$(git -C "$restored_solo" diff --cached --name-only)" ]] ||
    fail "restored solo intent-to-add worktree unexpectedly staged files"
}

# A locked worktree on an unmerged branch is kept without writing a backup:
# --confirm names the worktree that holds the branch, leaves the branch at
# its tip, writes no refs/cleanup-backups ref for it, and counts one failed
# removal.
locked_unmerged_worktree_keeps_branch_without_backup() {
  local repo="$tmp_real/locked-unmerged-repo"
  local locked="$tmp_real/locked-unmerged-wt"
  local dry_out="$tmp/locked-unmerged-dry-out"
  local dry_err="$tmp/locked-unmerged-dry-err"
  local out="$tmp/locked-unmerged-out"
  local err="$tmp/locked-unmerged-err"
  local tip rc=0 backups branch_line kept

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" worktree add -q -b locked-topic "$locked" main
  printf 'locked\n' >"$locked/locked.txt"
  git -C "$locked" add locked.txt
  git -C "$locked" commit -q -m 'locked work'
  tip=$(git -C "$repo" rev-parse refs/heads/locked-topic)
  git -C "$repo" worktree lock --reason 'keep locked' "$locked"

  verify_fixture_checkout "$repo"

  if ! (cd "$repo" && TMPDIR="$tmp" bash "$script") >"$dry_out" 2>"$dry_err"; then
    cat "$dry_err" >&2
    fail "dry run for locked unmerged worktree failed"
  fi
  grep -F -- "  $locked  branch=locked-topic" "$dry_out" >/dev/null ||
    fail "dry run did not list locked unmerged worktree: $(cat "$dry_out")"
  grep -F 'LOCKED' "$dry_out" >/dev/null ||
    fail "dry run did not mark locked worktree LOCKED: $(cat "$dry_out")"
  branch_line=$(grep -F -- '  locked-topic  ' "$dry_out" | head -n 1 || true)
  [[ -n "$branch_line" ]] ||
    fail "dry run did not list locked-topic branch: $(cat "$dry_out")"
  printf '%s\n' "$branch_line" | grep -F 'UNMERGED' >/dev/null ||
    fail "dry run did not mark locked-topic UNMERGED: $branch_line"
  printf '%s\n' "$branch_line" | grep -F 'IN_KEPT_WORKTREE' >/dev/null ||
    fail "dry run did not mark locked-topic IN_KEPT_WORKTREE: $branch_line"

  set +e
  (cd "$repo" && TMPDIR="$tmp" bash "$script" --confirm) >"$out" 2>"$err"
  rc=$?
  set -e
  [[ "$rc" -eq 1 ]] || {
    cat "$err" >&2
    cat "$out" >&2
    fail "locked unmerged confirm exited $rc, expected 1"
  }
  grep -F -- "worktree is locked; keeping: $locked" "$err" >/dev/null ||
    fail "locked worktree was not reported kept: $(cat "$err")"
  kept=$(grep -F 'keeping branch locked-topic:' "$err" | head -n 1 || true)
  [[ -n "$kept" ]] ||
    fail "locked branch was not reported kept: $(cat "$err")"
  case "$kept" in
    *"$locked"*) ;;
    *) fail "locked branch holder was not reported: $kept" ;;
  esac
  if grep -F 'Preserved unmerged tip:' "$out" | grep -F 'heads/locked-topic' >/dev/null; then
    fail "backup ref was written for locked branch: $(cat "$out")"
  fi
  if grep -F 'Deleting branch: locked-topic' "$out" >/dev/null; then
    fail "locked branch was deleted: $(cat "$out")"
  fi
  backups=$(git -C "$repo" for-each-ref --format='%(refname)' refs/cleanup-backups/)
  if printf '%s\n' "$backups" | grep -F '/heads/locked-topic' >/dev/null; then
    fail "backup ref was written for locked branch: $backups"
  fi
  [[ "$(git -C "$repo" rev-parse refs/heads/locked-topic)" == "$tip" ]] ||
    fail "locked branch moved or was deleted"
  [[ -d "$locked" ]] || fail "locked worktree was deleted"
  grep -Fx -- '  branch: locked-topic' "$err" >/dev/null ||
    fail "locked branch is not counted as a failed removal: $(cat "$err")"
}

# A staying worktree whose rebase state cannot be read might hold any branch:
# the dry run marks the selected branches IN_KEPT_WORKTREE, --confirm keeps
# exactly those and counts them as failed removals.
unreadable_rebase_state_marks_the_branches_confirm_keeps() {
  local repo="$tmp_real/unreadable-state-repo"
  local locked="$tmp_real/unreadable-state-wt"
  local dry_out="$tmp/unreadable-state-dry-out"
  local err="$tmp/unreadable-state-err"
  local git_dir branch line rc=0

  git init -q -b main "$repo"
  git -C "$repo" commit -q --allow-empty -m base
  git -C "$repo" branch agent-main
  git -C "$repo" branch merged-topic
  git -C "$repo" worktree add -q -b rebased-topic "$locked" main
  git -C "$locked" commit -q --allow-empty -m 'rebased work'
  git -C "$locked" checkout -q --detach
  git_dir=$(git -C "$locked" rev-parse --absolute-git-dir)
  mkdir "$git_dir/rebase-merge"
  printf 'refs/heads/rebased-topic\n' >"$git_dir/rebase-merge/head-name"
  chmod 000 "$git_dir/rebase-merge/head-name"
  git -C "$repo" worktree lock "$locked"

  verify_fixture_checkout "$repo"

  (cd "$repo" && TMPDIR="$tmp" bash "$script") >"$dry_out" ||
    fail "dry run with unreadable rebase state failed"
  for branch in merged-topic rebased-topic; do
    line=$(grep -F -- "  $branch  " "$dry_out" | head -n 1 || true)
    [[ "$line" == *IN_KEPT_WORKTREE* ]] ||
      fail "dry run did not mark $branch as kept: $(cat "$dry_out")"
  done

  (cd "$repo" && TMPDIR="$tmp" bash "$script" --confirm) >/dev/null 2>"$err" || rc=$?
  [[ "$rc" -eq 1 ]] || fail "confirm exited $rc, expected 1: $(cat "$err")"
  for branch in merged-topic rebased-topic; do
    git -C "$repo" show-ref --verify --quiet "refs/heads/$branch" ||
      fail "confirm deleted $branch, which the dry run marked as kept"
    grep -Fx -- "  branch: $branch" "$err" >/dev/null ||
      fail "$branch is not counted as a failed removal: $(cat "$err")"
  done
}

help_says_ignored_files_are_saved() {
  local help_out line
  help_out=$(make -C "$root" help)
  line=$(printf '%s\n' "$help_out" | grep -F 'make cleanup-branches' || true)
  [[ -n "$line" ]] || fail "make help has no cleanup-branches line: $help_out"
  printf '%s\n' "$line" | grep -F 'ignored files' >/dev/null ||
    fail "make help does not say ignored files are saved: $line"
  printf '%s\n' "$line" | grep -F 'build output' >/dev/null ||
    fail "make help does not except build output: $line"
}

run_cleanup_scenario
if [[ "$contaminated_child" -eq 0 ]]; then
  run_contaminated_fixture
  ignored_files_are_saved_and_build_output_is_not
  ignored_files_that_cannot_be_saved_keep_the_worktree
  unmerged_commit_is_restored_from_the_reported_ref
  missing_detached_worktree_unmerged_tip_is_pinned_before_pruning
  missing_detached_worktree_is_kept_when_pin_fails
  worktree_changed_after_listing_is_kept
  nested_invoking_checkout_keeps_outer_worktree
  nested_agent_main_checkout_keeps_outer_worktree
  nested_locked_worktree_keeps_outer_worktree
  locked_unmerged_worktree_keeps_branch_without_backup
  unreadable_rebase_state_marks_the_branches_confirm_keeps
  nested_hidden_edits_worktree_keeps_outer_worktree
  nested_unsavable_symlink_keeps_outer_worktree
  nested_oversized_ignored_keeps_outer_worktree
  intent_to_add_patches_restore_cleanly
  help_says_ignored_files_are_saved
  printf '%s\n' 'cleanup-branches fixture passed'
fi
