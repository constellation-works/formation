#!/usr/bin/env bash
if [ -z "${BASH_VERSION:-}" ]; then
    exec bash "$0" "$@"
fi
# scripts/check-dependency-direction.sh — STD-02 R1–R6, R16, R17 for this workspace.
#
# Both parts of this script run in `make structure` alongside the Rust
# module checks in crates/formation/tests/dependency_direction.rs.
#
#   1. Crate edges, read from Cargo's own package graph
#      (`cargo metadata --no-deps --locked`), which names each dependency by
#      its package, so a quoted key or a renamed dependency
#      (`files = { package = "cw-fs" }`) is seen for what it is. Every
#      workspace crate needs a policy below. A normal or build dependency may
#      name only the internal crates in ALLOWED and the cw-kit crates (`cw-*`,
#      from the satellites repository) in KIT, and never an external crate in
#      BANNED. A dev-dependency may name the kit crates in KIT and KIT_DEV;
#      other dev edges are free. A crate without a policy fails the check, so
#      a new member forces a decision. Needs cargo and jq.
#   2. Layout, naming and schema checks.
#
# Clippy states the file, environment, process and standard-stream boundaries
# (STD-02 R3, R5, R6, R15): `clippy.toml` disallows the paths, `make clippy`
# fails on a use outside the module that carries the reasoned
# `#![expect(clippy::disallowed_methods, ...)]`, and the crate edges above ban
# the rest (`tempfile`, `rustix`, `cw_fs` and `rusqlite` outside their crates).
# Keep both checks aligned with ARCHITECTURE.md (STD-02 R6).
set -euo pipefail
cd "$(dirname "$0")/.."

PREFIX="formation"
KIT_PREFIX="cw"
fail=0
err() { echo "dependency-direction: $*" >&2; fail=1; }

# --- 1. crate policies -------------------------------------------------------
# policy <crate>  -> sets ALLOWED (internal deps), KIT (cw-kit deps),
# KIT_DEV (cw-kit crates allowed as dev-dependencies only) and BANNED
# (external deps)
policy() {
  case "$1" in
    formation-store)
      ALLOWED=""
      # The one error type (cw-base), file access for the data directory and
      # the audit log (cw-fs), and the inbox database (cw-sqlite). The store
      # is the only crate that names cw-fs or cw-sqlite.
      KIT="cw-base cw-fs cw-sqlite"
      # Test isolation, for its unit tests' private temp roots.
      KIT_DEV="cw-testkit"
      # Persistence never parses arguments, draws on a terminal or installs a
      # log subscriber: those belong to surfaces. It reaches files only
      # through cw-fs and the database only through cw-sqlite, which
      # re-exports rusqlite, so it names no file or SQLite crate itself.
      BANNED="clap tracing-subscriber anstream anstyle termcolor terminal_size crossterm owo-colors colored tempfile rustix rusqlite libsqlite3-sys"
      ;;
    formation-core)
      ALLOWED="formation-store"
      # The one error type only: the apps reach files through the store.
      KIT="cw-base"
      # Test isolation, for its tests' private temp roots.
      KIT_DEV="cw-testkit"
      # The apps reach files only through the store, so they need no file or
      # process crate either.
      BANNED="clap tracing-subscriber anstream anstyle termcolor terminal_size crossterm owo-colors colored tempfile rustix rusqlite libsqlite3-sys"
      ;;
    formation)
      # The binary names only the core; the core re-exports the record shapes
      # it renders and the one error type (cw-base's, as formation_core::Error).
      ALLOWED="formation-core"
      # Tables and the terminal decision (cw-cli), and the environment
      # snapshot that decision reads (cw-app).
      KIT="cw-app cw-cli"
      # Test isolation: the temp root, the isolated child and goldens.
      KIT_DEV="cw-testkit"
      # SQLite belongs to the store alone.
      BANNED="rusqlite libsqlite3-sys"
      ;;
    *) return 1 ;;
  esac
}

contains() { # contains <word> <space-separated list>
  local word="$1" item
  for item in $2; do [[ "$item" == "$word" ]] && return 0; done
  return 1
}

# check_crate_edges: layer 1, on Cargo's package graph. Exits 2 when the
# graph cannot be read, so a broken manifest never passes as "no edges".
check_crate_edges() {
  local tool metadata members edges crate kind dep
  for tool in cargo jq; do
    if ! command -v "$tool" >/dev/null 2>&1; then
      echo "dependency-direction: cannot run: $tool is not installed" >&2
      exit 2
    fi
  done
  if ! metadata=$(cargo metadata --format-version 1 --no-deps --locked 2>/dev/null); then
    echo "dependency-direction: cannot run: cargo metadata failed" >&2
    exit 2
  fi
  # One line per workspace package: its name.
  members=$(jq -er '.packages[].name' <<<"$metadata") || {
    echo "dependency-direction: cannot run: cargo metadata gave no package list" >&2
    exit 2
  }
  # One line per edge: "<crate> <kind> <package>", kind normal, build or dev.
  edges=$(jq -er '.packages[] | .name as $crate
    | .dependencies[] | "\($crate) \(.kind // "normal") \(.name)"' <<<"$metadata") || edges=""
  while IFS= read -r crate; do
    policy "$crate" || err "crate '$crate' has no policy; add one here and a row in ARCHITECTURE.md"
  done <<<"$members"
  while read -r crate kind dep; do
    [[ -n "$crate" ]] || continue
    policy "$crate" || continue
    if [[ "$kind" == "dev" ]]; then
      if [[ "$dep" == "$KIT_PREFIX"-* ]]; then
        contains "$dep" "$KIT $KIT_DEV" ||
          err "$crate must not depend on kit crate $dep, even for tests (allowed: ${KIT:-none} ${KIT_DEV})"
      fi
    elif [[ "$dep" == "$PREFIX" || "$dep" == "$PREFIX"-* ]]; then
      contains "$dep" "$ALLOWED" || err "$crate must not depend on internal crate $dep"
    elif [[ "$dep" == "$KIT_PREFIX"-* ]]; then
      contains "$dep" "$KIT" || err "$crate must not depend on kit crate $dep (allowed: ${KIT:-none})"
    elif contains "$dep" "$BANNED"; then
      err "$crate must not depend on $dep (surface crate in the domain)"
    fi
  done <<<"$edges"
}

# --- 2. source and layout checks ----------------------------------------------------------
# ban <path> <extended-regex> <message>: fail if the pattern appears in
# non-test, non-comment lines of the Rust sources under <path> (a file or a
# directory).
ban() {
  local hits
  hits=$(grep -rnHE --include='*.rs' --exclude-dir=tests "$2" "$1" 2>/dev/null \
    | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' || true)
  if [[ -n "$hits" ]]; then
    echo "$hits" >&2
    err "$3"
  fi
}

STORE=crates/formation-store/src
CORE=crates/formation-core/src
CLI=crates/formation/src

# Record shapes hold no rules or clocks.
ban "$STORE/contract" 'fn check_|now_utc|SystemTime'                      "contracts hold shapes only: no checks across records and no clock"
[[ -e "$STORE/db/fsio.rs" ]] && err "store/db/fsio.rs: file access is the kit's cw-fs"
[[ -e "$STORE/driver/fs" || -e "$STORE/driver/fs.rs" ]] && err "store/driver/fs: there is no file driver; a file record's repository uses cw_fs directly"
# A statement that changes the schema appears only in driver/sqlite/schema/:
# one module per table and the one ordered list of steps.
schema_hits=$(grep -rnHiE --include='*.rs' --exclude-dir=tests \
    '\b(create|alter|drop)[[:space:]]+(table|index|view|trigger)\b|pragma[[:space:]]+user_version|Step::(sql|function)' \
    "$STORE" 2>/dev/null | grep -v "^$STORE/driver/sqlite/schema/" | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' || true)
if [[ -n "$schema_hits" ]]; then
  echo "$schema_hits" >&2
  err "a statement that changes the schema belongs in driver/sqlite/schema/"
fi
# A table's module exports named steps; only schema/mod.rs lists them, one by
# one, so a later step for an earlier table goes at the end (STD-03 R23).
list_hits=$(grep -rnHE --include='*.rs' '&\[(cw_sqlite::)?Step\]|\[(cw_sqlite::)?Step;' \
    "$STORE/driver/sqlite/schema" 2>/dev/null | grep -v "^$STORE/driver/sqlite/schema/mod.rs:" || true)
if [[ -n "$list_hits" ]]; then
  echo "$list_hits" >&2
  err "a table's schema module exports named steps; only driver/sqlite/schema/mod.rs lists them"
fi
[[ -e "$STORE/driver/sqlite/schema/mod.rs" ]] || err "store/driver/sqlite/schema/mod.rs: the one ordered list of schema steps is missing"
# The Rust test covers re-exports. Other public store items name no
# rusqlite or cw_sqlite type. (A pub(crate) item may.)
ban "$STORE"         '^[[:space:]]*pub[[:space:]]+(fn|struct|enum|type|const|static|trait)[^;{]*(rusqlite|cw_sqlite|Connection|Transaction|Reader|\bDb\b)' "the store's public surface names no rusqlite or cw_sqlite type"

# One chokepoint (R24): only runtime/exec.rs starts the runtime and the audit
# guard. An app's exec forwards to it and supplies its parts through `App`.
ban "$CORE/app" 'AuditGuard' "an app runs through runtime::exec; it must not start the audit guard"
for app in "$CORE"/app/*/mod.rs; do
  [[ -e "$app" ]] || continue
  # Platoon is a pure policy module, checked with the other rules below.
  [[ "$app" == "$CORE/app/platoon/mod.rs" ]] && continue
  grep -q 'runtime::exec::<' "$app" || err "${app#"$CORE"/}: exec must forward to runtime::exec"
done
# There is no shared app: code two apps need goes to the lower app or the runtime.
for shared in common shared util; do
  [[ -e "$CORE/app/$shared" || -e "$CORE/app/$shared.rs" ]] && err "core/app/$shared: put shared code in the lower app or in runtime/"
done
# An app's rules are pure: no store, no runtime, no composition (R5).
for rules in "$CORE/app/platoon" "$CORE"/app/*/rule.rs "$CORE"/app/*/rules; do
  [[ -e "$rules" ]] || continue
  ban "$rules" 'Store\b|Snapshot|Tx\b' "${rules#"$CORE"/}: rules are pure functions over record shapes"
done

# Binary: argument declarations, the mapping to an app, rendering (R2). Its
# crate edge names only the core, and its handlers open no store (they read no
# environment or file either, which Clippy checks).
ban "$CLI/command"  'Store\b|Runtime|Ctx\b'                             "a command handler maps arguments to an app command and opens no store"
# rusqlite is named only inside formation-store, tests included: another
# crate's test that needs hand-made store state uses the store's
# `test-support` feature.
sqlite_hits=$(grep -rnHE --include='*.rs' '\b(rusqlite|cw_sqlite)\b' crates 2>/dev/null \
    | grep -v '^crates/formation-store/' | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' || true)
if [[ -n "$sqlite_hits" ]]; then
  echo "$sqlite_hits" >&2
  err "rusqlite and cw_sqlite are named only inside formation-store"
fi

for retired_path in \
  "$STORE/db" \
  "$STORE/driver/sqlite/db" \
  "$CLI/command/mail.rs" \
  "$CLI/command/watch.rs" \
  "$CLI/command/probe.rs" \
  "$CLI/command/codex_wake.rs" \
  "$CLI/output/shared.rs"; do
  [[ ! -e "$retired_path" ]] || err "retired layout: $retired_path"
done
# The kit's test isolation is for tests only: no non-test source names it.
ban crates 'cw_testkit'                                                  "cw-testkit is a dev-dependency: only test code names it"

# Persisted shapes never fabricate a timestamp on read (R16).
ban crates 'serde\(default *= *"[A-Za-z_:]*(now|now_utc)"'    "a persisted timestamp must not default to the current time"

# A flat replacement can otherwise pass the edge rules by removing the
# modules the rules inspect. Keep the working template frame in each app.
for app in "$CORE/app/roster" "$CORE/app/mail"; do
  [[ -f "$app/mod.rs" ]] || err "missing application entry: $app/mod.rs"
done
for module in "$CORE/composition.rs" "$CORE/runtime/exec.rs" "$CLI/cli.rs" "$CLI/command/mod.rs" \
              "$STORE/store.rs" "$STORE/repository/mod.rs" "$STORE/contract/mod.rs" \
              "$STORE/driver/sqlite/schema/mod.rs"; do
  [[ -f "$module" ]] || err "missing template module: $module"
done

# Crate edges last: the source checks above run even where Cargo cannot.
check_crate_edges

if [[ "$fail" -eq 0 ]]; then
  echo "dependency-direction: ok"
fi
exit "$fail"
