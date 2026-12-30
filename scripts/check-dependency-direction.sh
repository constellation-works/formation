#!/usr/bin/env bash
if [ -z "${BASH_VERSION:-}" ]; then
    exec bash "$0" "$@"
fi
# scripts/check-dependency-direction.sh — STD-02 R1–R6, R16, R17 for this workspace.
#
# Two layers of checks, neither of which compiles, so the gate runs in
# `make ci-fast`:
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
#   2. Module edges inside a crate, as grep and grouped-import bans over
#      non-test sources. Only what a crate edge, item visibility and Clippy
#      cannot state is here.
#
# Clippy states the file, environment, process and standard-stream boundaries
# (STD-02 R3, R5, R6, R15): `clippy.toml` disallows the paths, `make clippy`
# fails on a use outside the module that carries the reasoned
# `#![expect(clippy::disallowed_methods, ...)]`, and the crate edges above ban
# the rest (`tempfile`, `rustix`, `cw_fs` and `rusqlite` outside their crates).
# This script holds the module rules and `std::net`, which has no
# `disallowed-*` entry because no Formation crate may name it at all.
#
# The layer order is written down in ARCHITECTURE.md; change it and this
# script in the same commit (STD-02 R6).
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

# --- 2. module bans ----------------------------------------------------------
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

# use_leaves <path>: print each path imported by a `use` tree (single- or
# multi-line, nested to any depth) in non-test, non-comment Rust sources, as
# tab-separated <file>:<line>, 0 for plain imports, 1 for grouped, 2 for inline references, path, the `as` name if any,
# the source line, and lexical scope.
use_leaves() {
  local files=() f
  while IFS= read -r f; do
    [[ -n "$f" ]] && files+=("$f")
  done < <(find "$1" -name '*.rs' -not -path '*/tests/*' 2>/dev/null | sort)
  [[ ${#files[@]} -eq 0 ]] && return 0
  awk -v apos="'" -v references="${2:-0}" '
    # Return the number of `#` delimiters if `quote_pos` opens a raw string
    # literal (`r"..."`, `br#"..."#`, `cr#"..."#`), else -1.
    function raw_prefix(src, quote_pos,    j, k, prev) {
      j = quote_pos - 1
      k = 0
      while (j >= 1 && substr(src, j, 1) == "#") {
        k++
        j--
      }
      if (j < 1 || substr(src, j, 1) != "r") return -1
      prev = (j > 1) ? substr(src, j - 1, 1) : ""
      if (prev == "" || prev !~ /[A-Za-z0-9_]/) return k
      if ((prev == "b" || prev == "c") && (j == 2 || substr(src, j - 2, 1) !~ /[A-Za-z0-9_]/)) return k
      return -1
    }
    # Return the index of the closing quote if a char or byte literal opens at
    # `i`, else 0 (a lifetime or a loop label).
    function char_end(src, i,    j) {
      if (substr(src, i + 1, 1) != "\\") return substr(src, i + 2, 1) == apos ? i + 2 : 0
      j = index(substr(src, i + 3), apos)
      return j ? i + 2 + j : 0
    }
    # Strip comments and mask string and char literals so their braces, quotes
    # and use-like text do not affect lexical scopes or imports.
    function strip_comments(src,    out, i, n, c, nextc, hashes, last) {
      out = ""
      n = length(src)
      for (i = 1; i <= n; i++) {
        c = substr(src, i, 1)
        nextc = (i < n) ? substr(src, i + 1, 1) : ""
        if (comment_depth > 0) {
          if (c == "/" && nextc == "*") {
            comment_depth++
            i++
          } else if (c == "*" && nextc == "/") {
            comment_depth--
            i++
            if (comment_depth == 0) out = out " "
          }
        } else if (in_raw) {
          if (c == "\"" && substr(src, i + 1, raw_hashes) == raw_end) {
            out = out " " raw_end
            i += raw_hashes
            in_raw = 0
          } else {
            out = out " "
          }
        } else if (in_str) {
          out = out " "
          if (c == "\\" && i < n) {
            i++
            out = out " "
          } else if (c == "\"") {
            in_str = 0
          }
        } else if (c == "/" && nextc == "/") {
          break
        } else if (c == "/" && nextc == "*") {
          comment_depth = 1
          i++
        } else if (c == "\"") {
          hashes = raw_prefix(src, i)
          if (hashes >= 0) {
            in_raw = 1
            raw_hashes = hashes
            raw_end = ""
            while (hashes-- > 0) raw_end = raw_end "#"
          } else {
            in_str = 1
          }
          out = out " "
        } else if (c == apos && (last = char_end(src, i))) {
          out = out " "
          i = last
        } else {
          out = out c
        }
      }
      return out
    }
    # A newline is whitespace on either side of ::. Keep the first
    # identifier and its location until another token ends the path.
    function finish_reference() {
      if (ref ~ /::/)
        printf "%s\t2\t%s\t\t%s\t%s\n", ref_loc, ref, ref_line, ref_scope
      ref = ""
      separator = 0
    }
    function reference(token, identifier) {
      if (token == "::" && ref != "" && !separator) {
        separator = 1
      } else if (identifier && separator) {
        ref = ref "::" token
        separator = 0
      } else {
        finish_reference()
        if (identifier) {
          ref = token
          ref_loc = FILENAME ":" FNR
          ref_line = $0
          ref_scope = FILENAME scope
        }
      }
    }
    # Every brace opens a lexical scope, but only mod NAME { adds
    # a module level for super. The declaration can also span lines.
    function scopes(text,    token, identifier) {
      while (match(text, /[A-Za-z_][A-Za-z_0-9]*|::|[^[:space:]]/)) {
        token = substr(text, RSTART, RLENGTH)
        text = substr(text, RSTART + RLENGTH)
        identifier = token ~ /^[A-Za-z_]/
        if (references) reference(token, identifier)
        if (token == "{") scope = scope "/" (module == 2 ? "m" : "") ++scope_id
        else if (token == "}") sub(/\/m?[0-9]+$/, "", scope)
        module = token == "mod" ? 1 : (module == 1 && identifier ? 2 : 0)
      }
    }
    # Add the word just read to the path, unless it renames it (`as x`).
    function take() {
      if (word == "as") {
        renamed = 1
      } else if (word != "" && renamed) {
        alias = word
      } else if (word != "") {
        path = path word
        pending = 1
      }
      word = ""
    }
    # A `,`, `}` or `;` ends a path: print each one once.
    function leaf() {
      take()
      if (pending) printf "%s:%d\t%d\t%s\t%s\t%s\t%s\n", FILENAME, FNR, grouped, path, alias, $0, FILENAME scope
      pending = renamed = 0
      alias = ""
    }
    FNR == 1 {
      finish_reference()
      module = in_use = comment_depth = in_str = in_raw = raw_hashes = scope_id = 0
      raw_end = scope = ""
    }
    END { finish_reference() }
    {
      line = strip_comments($0) " "
      # One pass per statement: a line may hold several.
      while (line != "") {
        if (!in_use) {
          if (!match(line, /(^|[];{}])[[:space:]]*(pub(\([^)]*\))?[[:space:]]+)?use[[:space:]]+/)) { scopes(line); break }
          use_end = RSTART + RLENGTH
          scopes(substr(line, 1, use_end - 1))
          line = substr(line, use_end)
          in_use = 1
          grouped = depth = pending = renamed = 0
          path = word = alias = stem[0] = ""
        }
        for (i = 1; i <= length(line); i++) {
          c = substr(line, i, 1)
          if (c ~ /[A-Za-z0-9_]/) {
            word = word c
          } else if (c == "{") {
            take()
            stem[++depth] = path
            grouped = 1
            pending = 0
          } else if (c == ",") {
            leaf()
            path = stem[depth]
          } else if (c == "}") {
            leaf()
            path = ""
            depth--
          } else if (c == ";") {
            leaf()
            in_use = 0
            break
          } else {
            take()
            if (c == ":") {
              path = path c
            } else if (c == "*") {
              path = path c
              pending = 1
            }
          }
        }
        # Keep the `;`: the next `use` is anchored on it.
        line = in_use ? "" : substr(line, i)
      }
    }
  ' "${files[@]}"
}

# ban_import <path> <prefix> <members_regex> <message>: fail if a grouped
# `use` tree imports a path that starts `<prefix>::<member>`, with <member>
# matching <members_regex>. Ungrouped paths are `ban`'s.
ban_import() {
  local target="$1" prefix="$2" members="$3" msg="$4"
  local hits
  hits=$(use_leaves "$target" \
    | awk -F'\t' -v banned="^(::)?($prefix)::($members)(::|\$)" \
        '$2 == 1 && $3 ~ banned { print $1 ":" $5 }')
  if [[ -n "$hits" ]]; then
    echo "$hits" >&2
    err "$msg"
  fi
}

# Check the subject order in docs/architecture/formation-core.md (R39).
# Resolve app aliases within their lexical scope. Each binding shadows
# an outer binding, including when its source is not the application module.
app_order_violations() {
  LC_ALL=C use_leaves "$1" 1 | LC_ALL=C awk -F'\t' '
    BEGIN {
      level["artifact"] = level["platoon"] = level["redact"] = level["wake"] = 1
      level["duty"] = level["rank"] = 2
      level["roster"] = 3
      level["grant"] = level["mail"] = 4
      level["request"] = level["watch"] = level["seat_view"] = 5
      level["status"] = level["hook"] = 6
      level["init"] = 7
      level["update"] = 8
    }
    function binding(scope, name,    key) {
      while (scope != "") {
        key = scope SUBSEP name
        if (key in bound) return key
        # Blocks inherit bindings. An inline module (/mN) starts its own namespace.
        if (!sub(/\/[0-9]+$/, "", scope)) break
      }
      return ""
    }
    function module_depth(file,    parts, count, nested) {
      sub(/^.*\/app\//, "", file)
      nested = substr(file, index(file, ".rs") + 3)
      sub(/\.rs.*/, ".rs", file)
      count = split(file, parts, "/")
      return gsub(/\/m[0-9]+/, "", nested) + count - (parts[count] == "mod.rs")
    }
    function is_app(path, scope,    key) {
      sub(/::self$/, "", path)
      if (path ~ /^(::)?crate::app$/) return 1
      if (path ~ /^super(::super)*::app$/)
        return gsub(/::/, "", path) == module_depth(scope) + 1
      if (path ~ /^super(::super)*$/)
        return 1 + gsub(/::/, "", path) == module_depth(scope)
      sub(/^self::/, "", path)
      if (path !~ /^[A-Za-z_][A-Za-z_0-9]*$/) return 0
      key = binding(scope, path)
      return key != "" ? app[key] : path == "app"
    }
    {
      # Source text can contain tabs. Scope is always the last field.
      loc[NR] = $1; path[NR] = $3; alias[NR] = $4; scope[NR] = $NF
      line[NR] = $5
      for (field = 6; field < NF; field++) line[NR] = line[NR] FS $field
      if ($2 == 2) next
      if (alias[NR] == "" && path[NR] !~ /\*$/) {
        name = path[NR]
        sub(/::self$/, "", name)
        sub(/^.*::/, "", name)
        alias[NR] = name
      }
      if (alias[NR] != "" && alias[NR] != "_") bound[scope[NR] SUBSEP alias[NR]] = 1
    }
    END {
      do {
        grew = 0
        for (i = 1; i <= NR; i++) {
          key = scope[i] SUBSEP alias[i]
          if (alias[i] != "" && !app[key] && is_app(path[i], scope[i])) {
            app[key] = 1; grew = 1
          }
        }
      } while (grew)
      for (i = 1; i <= NR; i++) {
        file = loc[i]
        sub(/^.*\/app\//, "", file)
        depth = module_depth(scope[i])
        from = file
        sub(/[.\/].*$/, "", from)
        if (!(from in level)) continue

        # A relative import must reach app, not a same-named local module.
        prefix = path[i]
        if (prefix ~ /^super::/) {
          for (n = 0; sub(/^super::/, "", prefix); n++) {}
          if (n == depth + 1) {
            if (!sub(/^app::/, "", prefix)) continue
          } else if (n != depth) continue
        } else if (!sub(/^(::)?crate::app::/, "", prefix)) {
          sub(/^self::/, "", prefix)
          root = prefix
          sub(/::.*/, "", root)
          if (!is_app(root, scope[i]) || !sub(/^[^:]+::/, "", prefix)) continue
        }
        sub(/::.*/, "", prefix)
        # Pure platoon policy cannot depend on another app, including
        # command subjects that have not yet been split out of roster.
        if (prefix != from && (from == "platoon" ||
            (prefix in level && level[from] <= level[prefix]) ||
            (from == "update" && prefix == "hook")))
          print loc[i] ": " from " must not import " prefix ": " line[i]
      }
    }
  '
}

STORE=crates/formation-store/src
CORE=crates/formation-core/src
CLI=crates/formation/src

# Store: no code here names a network primitive (files and processes are
# Clippy's); it reaches private seat credentials through the kit's cw-fs and
# the inbox database through the kit's cw-sqlite. driver/ sets each mechanism up and
# returns its handle; repository/ holds each record's use of it (its SQL and
# row mapping); audit events are another kind of stored record;
# contracts are shapes that know nothing of how they are stored and hold no
# rule (R4).
ban "$STORE"         'std::net'                                            "no crate of Formation opens a network socket"
ban_import "$STORE"  'std' 'net'                                           "no crate of Formation opens a network socket"
ban "$STORE/contract/audit.rs" 'cw_fs::|cw_sqlite\b'                           "audit contracts must not do I/O"
ban "$STORE/contract" 'crate::(db|driver|repository|store|Store)|super::super::|cw_fs::|cw_sqlite\b|rusqlite\b' "contracts are record shapes; they must not import db, the driver, repository, the store, file access or SQLite"
ban_import "$STORE/contract" 'crate' 'db|driver|repository|store|Store'    "contracts are record shapes; they must not import db, the driver, repository or the store"
ban "$STORE/contract" 'fn check_|now_utc|SystemTime'                      "contracts hold shapes only: no checks across records and no clock"
[[ -e "$STORE/db/fsio.rs" ]] && err "store/db/fsio.rs: file access is the kit's cw-fs"
[[ -e "$STORE/driver/fs" || -e "$STORE/driver/fs.rs" ]] && err "store/driver/fs: there is no file driver; a file record's repository uses cw_fs directly"
# rusqlite is named only through the kit's re-export (cw_sqlite::rusqlite),
# never as a crate of its own.
ban "$STORE"         '(^|[^:[:alnum:]_])rusqlite::|extern crate rusqlite'  "the store names rusqlite only through cw_sqlite's re-export"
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
# No mechanism in the store's public surface: a public item names no
# rusqlite or cw_sqlite type. (A pub(crate) item may.)
ban "$STORE"         '^[[:space:]]*pub[[:space:]]+(fn|struct|enum|type|use|const|static|trait)[^;{]*(rusqlite|cw_sqlite|Connection|Transaction|Reader|\bDb\b)' "the store's public surface names no rusqlite or cw_sqlite type"

# Core: apps, runtime and composition. Nothing in the core touches a file, a
# process or the environment outside composition.rs (Clippy); it reaches the
# data directory through the store (R5).
ban "$CORE"          'std::net'                                            "no crate of Formation opens a network socket"
# The record-access seam: the core reaches a record only through
# snapshot.<record>() and tx.<record>(), never a repository by its path.
ban "$CORE"          'formation_store::repository\b'                       "the core reaches a record through snapshot.<record>() or tx.<record>(), never formation_store::repository"
ban_import "$CORE"   'formation_store' 'repository'                         "the core reaches a record through snapshot.<record>() or tx.<record>(), never formation_store::repository"
ban_import "$CORE"   'std' 'net'                                           "no crate of Formation opens a network socket"
# The runtime sits below the apps; apps depend on it, never the reverse (R1).
ban "$CORE/runtime"  'crate::app'                                         "runtime must not import an app"
ban_import "$CORE/runtime" 'crate' 'apps?'                                  "runtime must not import an app"
# Duty holds pure file parsing and pinned-assignment checks below roster;
# roster reads pinned duties, never the reverse (R1).
ban "$CORE/app/duty" '(crate::app|super)::roster\b|\bapp::roster\b'         "duty must not import roster"
ban_import "$CORE/app/duty" 'crate::app' 'roster'                           "duty must not import roster"
ban_import "$CORE/app/duty" 'super(::super)*' 'roster'                                "duty must not import roster"
subject_hits=$(app_order_violations "$CORE/app")
if [[ -n "$subject_hits" ]]; then
  echo "$subject_hits" >&2
  err "core app imports must follow subject order"
fi
ban "$CORE/app/roster" '\b(app|super)::mail\b'                         "roster must not import mail"
ban_import "$CORE/app/roster" 'super(::super)*' 'mail'                     "roster must not import mail"
# Grant needs no mail state for the shared legacy write refusal, which lives
# in the runtime (R1).
ban "$CORE/app/grant" '\b(app|super)::mail\b'                             "grant must not import mail"
ban_import "$CORE/app/grant" 'crate::app' 'mail'                           "grant must not import mail"
ban_import "$CORE/app/grant" 'super(::super)*' 'mail'                      "grant must not import mail"
# One chokepoint (R24): only runtime/exec.rs starts the runtime and the audit
# guard. An app's exec forwards to it and supplies its parts through `App`.
ban "$CORE/app"     'AuditGuard|Runtime::start'                           "an app runs through runtime::exec; it must not start the runtime or the audit guard"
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
  ban "$rules" 'crate::(runtime|composition)|Store\b|Snapshot|Tx\b'      "${rules#"$CORE"/}: rules are pure functions over record shapes"
  ban_import "$rules" 'crate' 'runtime|composition'                       "${rules#"$CORE"/}: rules are pure functions over record shapes"
done

# Binary: argument declarations, the mapping to an app, rendering (R2). Its
# crate edge names only the core, and its handlers open no store (they read no
# environment or file either, which Clippy checks).
ban "$CLI/command"  'Store\b|Runtime|Ctx\b'                             "a command handler maps arguments to an app command and opens no store"
# Rendering is derived from payloads only; it never reaches back up (R1).
ban "$CLI/output"    'crate::(cli|command)'                                "output must not import cli or commands"
ban_import "$CLI/output" 'crate' 'cli|command'                             "output must not import cli or commands"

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

# Crate edges last: the module bans above run even where Cargo cannot.
check_crate_edges

if [[ "$fail" -eq 0 ]]; then
  echo "dependency-direction: ok"
fi
exit "$fail"
