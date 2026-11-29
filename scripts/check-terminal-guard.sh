#!/usr/bin/env bash
# scripts/check-terminal-guard.sh — STD-01 R12/R17 and STD-02 R15.
#
# Only the CLI's output module may touch stdout/stderr, query whether a
# stream is a terminal, or read the color and format environment. Anything
# else doing so would make a second, disagreeing decision.
#
# Clippy states the stream rules: `clippy.toml` disallows `io::stdout`,
# `io::stderr` and `IsTerminal::is_terminal` however the code spells the path,
# the workspace denies `print!`, `eprint!`, `println!`, `eprintln!` and `dbg!`,
# and the output module alone carries the reasoned
# `#![expect(clippy::disallowed_methods, ...)]`. `make clippy` runs them. This
# script keeps only what a path cannot state: the names of the color and
# format variables, which are string literals.
set -euo pipefail
cd "$(dirname "$0")/.."

OUTPUT_DIR=crates/formation/src/output
PATTERN='"NO_COLOR"|"CLICOLOR_FORCE"|"TERM"|"COLUMNS"|FORMATION_FORMAT'

hits=$(grep -rnE --include='*.rs' --exclude-dir=tests "$PATTERN" crates \
  | grep -v "^$OUTPUT_DIR/" \
  | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' || true)

if [[ -n "$hits" ]]; then
  echo "$hits" >&2
  echo "terminal-guard: the color and format environment belongs to $OUTPUT_DIR only" >&2
  exit 1
fi
echo "terminal-guard: ok"
