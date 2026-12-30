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
app="$scratch/crates/formation-core/src/app"
# Exercise one import at a time in a minimal app tree. Keep the archived
# crate graph and the other layers, independent of the current HEAD imports.
mv "$app" "$scratch/archived-app"
mkdir -p "$app"/{duty,mail,roster,grant,update}
for subject in duty mail roster grant update; do
  printf '%s\n' 'fn exec() { runtime::exec::<App, _>(); }' > "$app/$subject/mod.rs"
done
touch "$app/duty/file.rs" "$app/roster/close.rs"
file="$app/duty/file.rs"
original="$scratch/original.rs"
message='duty must not import roster'
failures=0
cp "$file" "$original"
# check <reject|accept> <source>: append the source to $file and run the gate.
check() {
  local expected="$1" source="$2" status=0
  cp "$original" "$file"
  printf '\n%s\n' "$source" >> "$file"
  (cd "$scratch" && bash scripts/check-dependency-direction.sh) >"$scratch/out" 2>"$scratch/err" || status=$?
  if [[ "$expected" == reject ]]; then
    if [[ "$status" != 1 ]] || ! grep -Fq "$message" "$scratch/err"; then
      printf 'expected rejection for %s (status %s):\n' "$source" "$status" >&2
      cat "$scratch/err" >&2
      failures=$((failures + 1))
    fi
  elif [[ "$status" != 0 ]]; then
    printf 'expected acceptance for %s (status %s):\n' "$source" "$status" >&2
    cat "$scratch/err" >&2
    failures=$((failures + 1))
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

cp "$original" "$file"
file="$app/roster/close.rs"
message='roster must not import mail'
cp "$file" "$original"
for source in \
  'use crate::app::mail;' \
  'use crate::app::{artifact, mail};' \
  'use super::super::mail;' \
  'use super::super::{artifact, mail};' \
  $'use crate::app;\nuse app::mail;' \
  $'use crate::app;\nuse app::{mail};' \
  $'use crate::app;\npub(crate) use app::{\n    artifact,\n    mail,\n};' \
  $'use crate::app;\nuse self::app::{mail};' \
  $'use crate::app as apps;\nuse apps::mail;' \
  $'use crate::{app as apps};\nuse apps::{mail};' \
  $'use crate::app::{self as apps};\nuse apps::{mail};' \
  $'use crate::app::{artifact::{self}, self as apps};\nuse apps::mail;' \
  $'use crate::app::{artifact::{self}, self as apps};\nuse apps::{mail};' \
  $'use crate::app as a;\nuse a as b;\nuse b::mail;' \
  $'use crate::app as a;\nuse a::{self as b};\nuse b::{mail};' \
  $'use b::{mail};\nuse a as b;\nuse crate::app as a;' \
  'use crate::app as a; use a as b; use b::mail;' \
  'use crate::app as a; use a::{self as b}; use b::{mail};' \
  'mod nested { use crate::app as a; use a as b; use b::{mail}; }' \
  'use crate::app as a; fn example() { a::mail::send(); }' \
  'const EXAMPLE: u8 = 0; use crate::app::{mail};' \
  'const EXAMPLE: &str = "{ use x; }"; use crate::app::{mail};' \
  $'const QUOTE: char = \'"\'; use crate::app::{mail};' \
  $'const QUOTE: char = \'\\"\'; const EXAMPLE: &str = ";"; use crate::app::{mail};'; do
  check reject "$source"
done
# Grouped import text inside a literal is not an import.
for source in \
  'const EXAMPLE: &str = "Example: { use crate::app::{mail}; }";' \
  'const EXAMPLE: &str = r#"Example: { use crate::app::{mail}; }"#;' \
  $'const EXAMPLE: &str = "Example: {\n    use crate::app::{mail};\n}";' \
  $'const QUOTE: char = \'\\"\'; const EXAMPLE: &str = "Example: { use crate::app::{mail}; }";'; do
  check accept "$source"
done
check accept 'use formation_store::contract::{audit, message};'
check accept $'use formation_store::contract;\nuse contract::{message as mail};'
check accept $'use crate::app;\nuse app::{artifact};'
check accept $'use crate::app as apps;\nuse apps::{artifact};'
check accept $'use crate::app::{artifact::{self as other}, self as apps};\nuse other::{mail};'
check accept $'use formation_store::contract as a;\nuse a as b;\nuse b::{audit, message as mail};'
check accept 'use crate::app as a; use a as b; use b::{artifact};'
check accept 'mod first { use crate::app as a; } mod second { use super::local::message as a; use a as b; use b::mail; }'
check accept 'use crate::app as a; mod nested { use super::local::a; use a as b; use b::mail; }'
check accept 'mod first { use crate::app as a; } mod second { use super::local::message as a; use a::{self as b}; use b::{mail}; }'
printf '%s\n' 'use crate::app as a;' > "$app/roster/scope_fixture.rs"
check accept 'use super::local::message as a; use a as b; use b::mail;'
rm "$app/roster/scope_fixture.rs"
message='roster must not import grant'
check reject 'use crate::app::grant;'
check reject 'use super::super::{artifact, grant as permissions};'
check reject 'use crate::{app as a}; use a::{grant::EffectiveSeat as Seat};'
check reject 'use super::super as a; use a::{grant};'
check reject 'use crate::app as a; use a as b; use b::grant;'
check reject $'mod child {\n\tuse crate::app as a;\n    fn example() { a::grant::read(); }\n}'
check accept 'use crate::app as a; mod nested { use super::local::a; use a::grant; }'
check reject 'fn example() { crate::app::grant::read(); }'
check reject 'use crate::app as a; fn example() { self::a :: grant::read(); }'
check accept 'use crate::app as a;
    mod nested { use super::local::a; fn example() { a::grant::read(); } }
    mod child { mod a { pub mod grant { pub fn read() {} } } fn example() { a::grant::read(); } }'
check accept 'use formation_store::contract::{grant as local};'
message='roster must not import seat_view'
check reject 'use crate::app::{seat_view as view};'

cp "$original" "$file"
file="$app/grant/mod.rs"
cp "$file" "$original"
message='grant must not import hook'
check reject 'use crate::app as a; use a::{hook::hidden};'
check accept 'use crate::app::roster::{catalog, keeper}; use crate::runtime::hidden;'
cp "$original" "$file"
file="$app/update/mod.rs"
cp "$file" "$original"
message='update must not import hook'
check reject 'use super::{hook::hidden};'
check accept 'use super::init::HookProvider; use crate::runtime::hidden;'
cp "$original" "$file"
mkdir -p "$app/platoon"
file="$app/platoon/plan.rs"
touch "$file" "$app/platoon/mod.rs"
cp "$file" "$original"
for subject in rank roster unit group; do
  message="platoon must not import $subject"
  check reject "use crate::app::{$subject as command};"
done
message='platoon must not import roster'
check reject 'use super::super::{roster::Command};'
check reject 'use crate::app as a; fn example() { a::roster::exec(); }'
message='rules are pure functions over record shapes'
check reject 'use crate::{runtime::Ctx};'
check accept 'use super::catalog; use formation_store::contract::roster::Rank;'
cp "$original" "$file"
file="$app/roster/mod.rs"
cp "$file" "$original"
# From roster/mod.rs two parents reach the crate root.
message='roster must not import mail'
check reject 'use super::super::app::{mail};'
check accept 'pub use crate::app::platoon::plan::{decode_plan, validate_plan};'
message='roster must not import grant'
check reject 'fn example() { crate::app::
    grant::read(); }'
check accept 'fn example() { crate::app
    ::rank::read(); }'
# Tabs in source must not shift the scope of imports or inline paths.
check reject $'mod child {\n\tuse super::super::grant::TOKEN;\n}'
check reject $'mod child\n{ fn example() {\n\tsuper::super::super::app::grant::read();\n} }'
check accept 'mod grant { pub const TOKEN: u8 = 0; }
    mod child { use super::grant::TOKEN; }'
check accept 'mod app { pub mod grant { pub const TOKEN: u8 = 0; } }
    mod child { use super::app::grant::TOKEN; }'
[[ "$failures" -eq 0 ]] || exit 1
printf '%s\n' 'dependency-direction self-test: passed'
