#!/usr/bin/env bash
# Keep make's exit status and live output while reporting test timings.
set -euo pipefail
work=$(mktemp -d)
trap 'rm -f "$work/cargo" "$work/log" "$work/doctest-time"; rmdir "$work"' EXIT
log=$work/log
: >"$log"
export TEST_COST_CARGO=$(command -v cargo)
export TEST_COST_DOCTEST_TIME=$work/doctest-time
cat >"$work/cargo" <<'WRAPPER'
#!/usr/bin/env bash
if [[ ${1-} == test && ${2-} == --workspace && ${3-} == --doc ]]; then
    SECONDS=0
    status=0
    "$TEST_COST_CARGO" "$@" || status=$?
    printf '%s\n' "$SECONDS" >"$TEST_COST_DOCTEST_TIME"
    exit "$status"
fi
exec "$TEST_COST_CARGO" "$@"
WRAPPER
chmod +x "$work/cargo"
SECONDS=0
# pipefail would report a failed tee in place of make's status, so read each stage's own status.
set +e
make ci CARGO="$work/cargo" 2>&1 | tee "$log"
stages=("${PIPESTATUS[@]}")
set -e
status=${stages[0]}
capture_status=${stages[1]}
{
	echo '### Test execution cost'
	echo "Runner: $RUNNER_OS. Nextest rows exclude compilation."
	echo
	echo '| Seconds | Tests run | Skipped |'
	echo '| ---: | ---: | ---: |'
	LC_ALL=C awk '
        { gsub(/\033\[[0-9;]*m/, "") }
        /^[[:space:]]*Summary \[ *[0-9.]+s\] [0-9]+ tests? run: .* [0-9]+ skipped/ {
            sub(/^[[:space:]]*Summary \[ */, "")
            sub(/s\] /, " ")
            if ($1 ~ /^[0-9.]+$/ && $2 ~ /^[0-9]+$/ && $(NF-1) ~ /^[0-9]+$/) {
                printf "| %s | %s | %s |\n", $1, $2, $(NF-1)
                rows++
            }
        }
        END { if (!rows) print "\nNo nextest timing available." }
    ' "$log"
	echo
	if [[ -f $TEST_COST_DOCTEST_TIME ]]; then
		echo '| Invocation | Wall-clock seconds |'
		echo '| --- | ---: |'
		printf '| Doctests (including compilation) | %s |\n' "$(cat "$TEST_COST_DOCTEST_TIME")"
		echo
	else
		echo 'Doctest timing unavailable (invocation not reached).'
		echo
	fi
	echo "Full make ci elapsed time including builds and other checks: ${SECONDS}s (exit $status)."
	if [[ $capture_status -ne 0 ]]; then
		echo "Test cost log capture failed (exit $capture_status); nextest rows may be incomplete."
	fi
} >>"$GITHUB_STEP_SUMMARY"
if [[ $status -ne 0 ]]; then
	exit "$status"
fi
exit "$capture_status"
