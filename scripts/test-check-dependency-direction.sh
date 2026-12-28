#!/usr/bin/env bash
# Run the shipped dependency gate over a throwaway tree that holds only its
# required layout: green as it stands, then with one roster source per row.
# A cargo stand-in gives the package graph, so nothing is built.
set -euo pipefail

gate="$(cd "$(dirname "$0")" && pwd)/check-dependency-direction.sh"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/formation-test-dependency-direction.XXXXXX")
trap 'rm -rf "$scratch"' EXIT

mkdir "$scratch/bin"
cat > "$scratch/bin/cargo" <<'CARGO'
#!/bin/sh
printf '%s\n' '{"packages":[{"name":"formation","dependencies":[]}]}'
CARGO
chmod +x "$scratch/bin/cargo"

tree="$scratch/tree"
core="$tree/crates/formation-core/src"
store="$tree/crates/formation-store/src"
cli="$tree/crates/formation/src"
for module in "$core/composition.rs" "$core/runtime/exec.rs" "$cli/cli.rs" "$cli/command/mod.rs" \
              "$store/store.rs" "$store/repository/mod.rs" "$store/contract/mod.rs" \
              "$store/driver/sqlite/schema/mod.rs"; do
  mkdir -p "${module%/*}"
  : > "$module"
done
for app in roster mail; do
  mkdir -p "$core/app/$app"
  printf 'pub fn exec() { runtime::exec::<App>() }\n' > "$core/app/$app/mod.rs"
done
mkdir "$tree/scripts"
cp "$gate" "$tree/scripts/"

failures=0

# check <ok|refuse> <case> <source line>...: write the lines as one roster
# source and run the gate.
check() {
  local expect=$1 label=$2 status=0 output
  shift 2
  printf '%s\n' "$@" > "$core/app/roster/case.rs"
  output=$(PATH="$scratch/bin:$PATH" bash "$tree/scripts/check-dependency-direction.sh" 2>&1) ||
    status=$?
  case "$expect" in
    ok) [[ "$status" -eq 0 ]] && return 0 ;;
    refuse) [[ "$status" -eq 1 && "$output" == *"roster must not import mail"* ]] && return 0 ;;
  esac
  printf 'FAIL %s: expected %s, got status %s\n%s\n' "$label" "$expect" "$status" "$output" >&2
  failures=$((failures + 1))
}

check ok 'no import'

check refuse 'direct' 'use crate::app::mail;'
check refuse 'grouped' 'use crate::app::{duty, mail};'
check refuse 'nested-relative' 'use super::super::mail;'
check refuse 'nested-relative grouped' 'use super::super::{duty, mail};'
check refuse 'separate app, single' 'use crate::app;' 'use app::mail;'
check refuse 'separate app, grouped' 'use crate::app;' 'use app::{mail};'
check refuse 'separate app, grouped over lines' \
  'use crate::app;' 'pub(crate) use app::{' '    duty,' '    mail,' '};'
check refuse 'separate app, self path' 'use crate::app;' 'use self::app::{mail};'
check refuse 'relative app, grouped' 'use super::super::app::{mail};'
check refuse 'renamed app, single' 'use crate::app as apps;' 'use apps::mail;'
check refuse 'renamed app, grouped' 'use crate::{app as apps};' 'use apps::{mail};'
check refuse 'renamed app self, grouped' \
  'use crate::app::{' '    self as apps,' '};' 'use apps::{mail};'

check ok 'store mail contracts' \
  'use formation_store::contract::{audit, message};' \
  'use formation_store::contract;' \
  'use contract::{message as mail};'
check ok 'separate app, other module' 'use crate::app;' 'use app::{duty};'
check ok 'renamed app, other module' 'use crate::app as apps;' 'use apps::{duty};'

if [[ "$failures" -ne 0 ]]; then
  exit 1
fi
printf 'dependency-direction roster import cases passed\n'
