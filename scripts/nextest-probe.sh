#!/usr/bin/env bash
# Classify the installed cargo-nextest against .config/nextest.toml's
# nextest-version for `make test` and `make goldens` (STD-02 R26).
#
# stdout, exit 0, one of:
#   ready            nextest is installed and meets the required version
#   missing          cargo has no nextest subcommand
#   stale <version>  nextest is installed but older than the required version
# Anything else (a config that does not parse, an unexpected exit status) is
# not an old runner: the nextest diagnostic goes to stderr and the exit is 1,
# so the caller stops instead of running plain `cargo test` without the
# configured safeguards.
#
# CARGO names the cargo command (default `cargo`).
set -uo pipefail

cargo=${CARGO:-cargo}
# nextest's REQUIRED_VERSION_NOT_MET exit status.
required_version_not_met=92

# $cargo is a command that may carry arguments, so it is left unquoted.
# shellcheck disable=SC2086
probe_err=$($cargo nextest show-config version 2>&1 >/dev/null)
status=$?

if [ "$status" -eq 0 ]; then
	echo ready
	exit 0
fi

# shellcheck disable=SC2086
if ! installed_out=$($cargo nextest --version 2>/dev/null); then
	echo missing
	exit 0
fi

# An install too old to know `show-config version` is stale as well.
if [ "$status" -eq "$required_version_not_met" ] \
	|| { [ "$status" -eq 2 ] && printf '%s\n' "$probe_err" | grep -qi "unrecognized subcommand"; }; then
	installed=$(printf '%s\n' "$installed_out" | head -n 1 | awk '{print $2}')
	echo "stale ${installed:-unknown}"
	exit 0
fi

echo "error: cargo nextest show-config version failed with status $status; not falling back to plain cargo test." >&2
printf '%s\n' "$probe_err" >&2
exit 1
