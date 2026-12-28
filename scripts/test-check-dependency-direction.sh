#!/usr/bin/env bash
# Exercise the public dependency gate in an isolated copy of the checkout.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$root/.orbit/tmp"
scratch=$(mktemp -d "$root/.orbit/tmp/dependency-test.XXXXXXXX")
note=""
# Remove the archive on success and on any early error (STD-03 R4). The
# --early-error path stops before extracting so the trap is checked without
# a second full archive.
trap 'rm -rf "$scratch"; [[ -z "$note" ]] || rm -f "$note"' EXIT
if [[ "${1:-}" == --early-error ]]; then
  printf '%s\n' "$scratch" > "${2:?early-error note path}"
  exit 1
fi
note=$(mktemp "$root/.orbit/tmp/dependency-early-note.XXXXXXXX")
early_status=0
bash "$0" --early-error "$note" || early_status=$?
early_path=$(cat "$note")
rm -f "$note"
note=""
if [[ "$early_status" -eq 0 || -z "$early_path" || -e "$early_path" ]]; then
  printf 'early-error cleanup failed (status %s, path %s)\n' "$early_status" "${early_path:-missing}" >&2
  exit 1
fi
git -C "$root" archive HEAD | tar -x -C "$scratch"
cp "$root/scripts/check-dependency-direction.sh" "$scratch/scripts/check-dependency-direction.sh"
file="$scratch/crates/formation-core/src/app/duty/file.rs"
original="$scratch/original-duty.rs"
cp "$file" "$original"
check() {
  local expected="$1" source="$2" status=0
  cp "$original" "$file"
  printf '\n%s\n' "$source" >> "$file"
  (cd "$scratch" && bash scripts/check-dependency-direction.sh) >"$scratch/out" 2>"$scratch/err" || status=$?
  if [[ "$expected" == reject ]]; then
    if [[ "$status" != 1 ]] || ! grep -Fq 'duty must not import roster' "$scratch/err"; then
      printf 'expected rejection for %s (status %s):\n' "$source" "$status" >&2
      cat "$scratch/err" >&2
      exit 1
    fi
  elif [[ "$status" != 0 ]]; then
    printf 'expected acceptance for %s (status %s):\n' "$source" "$status" >&2
    cat "$scratch/err" >&2
    exit 1
  fi
}
for source in \
  'use crate::app::roster::catalog;' \
  'use crate::app::{artifact, roster};' \
  'use super::roster::catalog;' \
  'use super::{artifact, roster};' \
  'use super::super::roster::catalog;' \
  'use super::super::{artifact, roster};' \
  'use super::super::{roster::catalog};'; do
  check reject "$source"
done
check accept 'use crate::app::artifact;'
check accept 'use formation_store::contract::roster::Rank;'
printf '%s\n' 'dependency-direction self-test: passed'
