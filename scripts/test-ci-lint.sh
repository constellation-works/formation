#!/usr/bin/env bash
# Regression fixture for `make ci-lint`: both Clippy passes finish before
# `cargo deny check` starts, serially and under `make -j2`. It drives the
# repository Makefile's public targets with a Cargo stand-in (CARGO=...), so no
# real Clippy or cargo-deny runs and nothing touches the network.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/formation-test-ci-lint.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
unset MAKEFLAGS MFLAGS

mkdir "$scratch/bin"
cat > "$scratch/bin/cargo" <<'FAKE'
#!/bin/sh
# Cargo stand-in. A Clippy pass or cargo-deny check appends "begin <args>" when
# it starts and "end <args>" when it exits, to $FIXTURE_LOG. The first Clippy
# pass (--lib) waits up to $FIXTURE_HOLD_POLLS tenths of a second for cargo-deny
# to create $FIXTURE_MARKER, so an early policy check lands inside that pass.
set -eu
case "$1" in
clippy)
  printf 'begin %s\n' "$*" >> "$FIXTURE_LOG"
  case " $* " in
  *" --lib "*)
    polls=0
    while [ ! -e "$FIXTURE_MARKER" ] && [ "$polls" -lt "$FIXTURE_HOLD_POLLS" ]; do
      sleep 0.1
      polls=$((polls + 1))
    done
    ;;
  esac
  printf 'end %s\n' "$*" >> "$FIXTURE_LOG"
  ;;
deny)
  if [ "$2" = "--version" ]; then
    exit "$FIXTURE_DENY_VERSION_STATUS"
  fi
  printf 'begin %s\n' "$*" >> "$FIXTURE_LOG"
  : > "$FIXTURE_MARKER"
  printf 'end %s\n' "$*" >> "$FIXTURE_LOG"
  ;;
*)
  printf 'cargo stand-in: unexpected invocation: %s\n' "$*" >&2
  exit 2
  ;;
esac
FAKE
chmod +x "$scratch/bin/cargo"

lib='clippy --workspace --lib --bins --locked -- -D warnings'
all='clippy --workspace --all-targets --locked -- -D warnings'
printf 'begin %s\nend %s\nbegin %s\nend %s\n' "$lib" "$lib" "$all" "$all" > "$scratch/clippy.log"
printf 'begin deny check\nend deny check\n' > "$scratch/deny.log"
cat "$scratch/clippy.log" "$scratch/deny.log" > "$scratch/ordered.log"
: > "$scratch/empty.log"

# run_make NAME HOLD VERSION_STATUS CI MAKE_ARG...
# Runs make in the repository root against the stand-in. The stand-in log lands
# in $scratch/NAME/log and make's exit status in RUN_STATUS.
run_make() {
  local name=$1 hold=$2 version_status=$3 ci=$4
  shift 4
  local dir="$scratch/$name"
  mkdir -p "$dir"
  : > "$dir/log"
  RUN_STATUS=0
  env CI="$ci" CARGO_HOME="$scratch/cargo-home" \
    FIXTURE_LOG="$dir/log" FIXTURE_MARKER="$dir/deny-started" \
    FIXTURE_HOLD_POLLS="$hold" FIXTURE_DENY_VERSION_STATUS="$version_status" \
    make -C "$root" CARGO="$scratch/bin/cargo" "$@" >"$dir/stdout" 2>"$dir/stderr" || RUN_STATUS=$?
}

fail() {
  printf 'ci-lint fixture: %s\n' "$*" >&2
  exit 1
}

# check_run NAME ok|fail LOG: make succeeded or failed as stated, and the
# stand-in log equals LOG exactly.
check_run() {
  local name=$1 want=$2 expected=$3
  if [ "$want" = ok ] && [ "$RUN_STATUS" -ne 0 ]; then
    cat "$scratch/$name/stderr" >&2
    fail "$name: make exited $RUN_STATUS, expected success"
  fi
  if [ "$want" = fail ] && [ "$RUN_STATUS" -eq 0 ]; then
    fail "$name: make succeeded, expected a failure"
  fi
  if ! diff -u "$expected" "$scratch/$name/log" > "$scratch/$name/diff"; then
    cat "$scratch/$name/diff" >&2
    fail "$name: stand-in calls ran in the wrong order"
  fi
}

# expect_stderr NAME TEXT: make's stderr contains TEXT.
expect_stderr() {
  if ! grep -F -q -- "$2" "$scratch/$1/stderr"; then
    cat "$scratch/$1/stderr" >&2
    fail "$1: stderr lacks: $2"
  fi
}

# Standalone targets keep their lint flags, and cargo-deny keeps its local
# (warn and skip) and CI (fail) behaviour when it is missing.
run_make clippy-alone 0 0 "" clippy
check_run clippy-alone ok "$scratch/clippy.log"

run_make deny-alone 0 0 "" deny
check_run deny-alone ok "$scratch/deny.log"

run_make deny-missing-local 0 1 "" deny
check_run deny-missing-local ok "$scratch/empty.log"
expect_stderr deny-missing-local "warning: cargo-deny not installed"

run_make deny-missing-ci 0 1 true deny
check_run deny-missing-ci fail "$scratch/empty.log"
expect_stderr deny-missing-ci "error: cargo-deny is not installed"

# Under CI the policy check still runs after both Clippy passes.
run_make ci-lint-missing-ci 0 1 true ci-lint
check_run ci-lint-missing-ci fail "$scratch/clippy.log"
expect_stderr ci-lint-missing-ci "error: cargo-deny is not installed"

# The public target, serially and with parallel jobs.
run_make ci-lint-serial 50 0 "" ci-lint
check_run ci-lint-serial ok "$scratch/ordered.log"

run_make ci-lint-parallel 50 0 "" -j2 ci-lint
check_run ci-lint-parallel ok "$scratch/ordered.log"

# Negative control: the old shape, with the two lint targets as independent
# prerequisites of a copy of ci-lint. The fixture must see cargo-deny start
# during the first Clippy pass, or it cannot judge the ordering above.
legacy="$scratch/legacy.mk"
printf 'include %s\n\n.PHONY: legacy-ci-lint\nlegacy-ci-lint: clippy deny\n' "$root/Makefile" > "$legacy"
run_make legacy-parallel 50 0 "" -j2 -f "$legacy" legacy-ci-lint
legacy_log="$scratch/legacy-parallel/log"
first_clippy_end=$(grep -Fxn -- "end $lib" "$legacy_log" | cut -d: -f1 || true)
deny_begin=$(grep -Fxn -- 'begin deny check' "$legacy_log" | cut -d: -f1 || true)
if [ -z "$first_clippy_end" ] || [ -z "$deny_begin" ] || [ "$deny_begin" -gt "$first_clippy_end" ]; then
  cat "$legacy_log" >&2
  fail "control: the parallel-prerequisite shape did not start cargo-deny during the first Clippy pass, so the ordering check is inconclusive"
fi

printf 'ci-lint fixture: ok\n'
