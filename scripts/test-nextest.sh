#!/usr/bin/env bash
# Exercise `make test` and `make goldens` against a cargo stand-in that plays a
# missing, stale, compatible, config-error and otherwise-failing nextest
# (STD-02 R26): a missing or stale runner falls back to plain `cargo test`
# locally and is refused under CI; any other probe failure stops the target
# without running plain `cargo test`.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$root/.orbit/tmp"
scratch=$(mktemp -d "$root/.orbit/tmp/nextest-test.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT

# The stand-in answers the nextest probes per FAKE_NEXTEST and records every
# other invocation in FAKE_CARGO_LOG.
cat > "$scratch/cargo" <<'CARGO'
#!/usr/bin/env bash
if [ "${1:-}" = nextest ]; then
  case "${2:-}" in
    --version)
      case "$FAKE_NEXTEST" in
        missing) echo "error: no such command: \`nextest\`" >&2; exit 101 ;;
        stale) echo "cargo-nextest 0.9.136 (1d5bf1ec9 2026-05-16)"; echo "release: 0.9.136"; exit 0 ;;
        *) echo "cargo-nextest 0.9.200 (abcdef012 2026-12-01)"; exit 0 ;;
      esac ;;
    show-config)
      case "$FAKE_NEXTEST" in
        missing) echo "error: no such command: \`nextest\`" >&2; exit 101 ;;
        stale)
          echo "error: update nextest with cargo nextest self update, or bypass check with --override-version-check" >&2
          exit 92 ;;
        compatible) echo "evaluation result: meets required version"; exit 0 ;;
        parse)
          echo "error: failed to parse nextest config at \`.config/nextest.toml\`" >&2
          echo "  TOML parse error at line 1, column 9" >&2
          exit 96 ;;
        other) echo "error: probe exploded" >&2; exit 1 ;;
      esac ;;
  esac
fi
printf '%s\n' "$*" >> "$FAKE_CARGO_LOG"
CARGO
chmod +x "$scratch/cargo"

export FAKE_CARGO_LOG="$scratch/calls.log"
failures=0

fail() {
  printf 'FAIL %s\n' "$*" >&2
  failures=$((failures + 1))
}

# check <target> <nextest state> <CI value> <expect: ok|refuse|error> <ran: nextest|cargo|none>
check() {
  local target=$1 state=$2 ci=$3 expect=$4 ran=$5 label status
  label="make $target ($state, CI=${ci:-unset})"
  : > "$FAKE_CARGO_LOG"
  status=0
  FAKE_NEXTEST=$state make -s -C "$root" "$target" CARGO="$scratch/cargo" CI="$ci" \
    > "$scratch/out" 2> "$scratch/err" || status=$?

  case $expect in
    ok) [ "$status" -eq 0 ] || fail "$label: expected success, got $status" ;;
    *) [ "$status" -ne 0 ] || fail "$label: expected failure, got success" ;;
  esac

  case $ran in
    nextest)
      grep -q '^nextest run' "$FAKE_CARGO_LOG" || fail "$label: nextest did not run"
      if [ "$target" = goldens ] && grep -q '^test ' "$FAKE_CARGO_LOG"; then
        fail "$label: plain cargo test ran"
      fi ;;
    cargo)
      grep -q '^test ' "$FAKE_CARGO_LOG" || fail "$label: plain cargo test did not run"
      if grep -q '^nextest run' "$FAKE_CARGO_LOG"; then fail "$label: nextest ran"; fi ;;
    none)
      [ ! -s "$FAKE_CARGO_LOG" ] || fail "$label: cargo ran: $(tr '\n' ';' < "$FAKE_CARGO_LOG")" ;;
  esac

  case $state in
    missing)
      if [ "$expect" = refuse ]; then
        grep -q 'cargo-nextest is not installed; CI requires it' "$scratch/err" || fail "$label: no missing-runner refusal"
      else
        grep -q 'cargo-nextest not installed' "$scratch/err" || fail "$label: no missing-runner warning"
      fi ;;
    stale)
      if [ "$expect" = refuse ]; then
        grep -q 'cargo-nextest 0.9.136 is older than the required 0.9.145.*CI requires it' "$scratch/err" || fail "$label: no stale-runner refusal"
      else
        grep -q 'cargo-nextest 0.9.136 is older than the required 0.9.145.*falling back' "$scratch/err" || fail "$label: no stale-runner warning"
      fi ;;
    parse)
      grep -q 'TOML parse error' "$scratch/err" || fail "$label: config diagnostic hidden"
      if grep -q 'older than' "$scratch/err"; then fail "$label: config error reported as an outdated runner"; fi ;;
    other)
      grep -q 'probe exploded' "$scratch/err" || fail "$label: probe diagnostic hidden"
      if grep -q 'older than' "$scratch/err"; then fail "$label: probe error reported as an outdated runner"; fi ;;
  esac
}

for target in test goldens; do
  check "$target" missing '' ok cargo
  check "$target" missing true refuse none
  check "$target" stale '' ok cargo
  check "$target" stale true refuse none
  check "$target" compatible '' ok nextest
  check "$target" compatible true ok nextest
  check "$target" parse '' error none
  check "$target" parse true error none
  check "$target" other '' error none
  check "$target" other true error none
done

if [ "$failures" -ne 0 ]; then
  printf '%d nextest probe check(s) failed\n' "$failures" >&2
  exit 1
fi
echo "nextest probe checks passed"
