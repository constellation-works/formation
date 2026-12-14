#!/usr/bin/env bash
# Run .github/test-cost.sh at its entry point against make, tee and cargo stand-ins.
# The wrapper header claims it keeps make's exit status (STD-04 §R13), so make's
# status must win when log capture also fails, and a failed capture must stay
# visible in the summary and the exit status when make passes.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$root/.orbit/tmp"
scratch=$(mktemp -d "$root/.orbit/tmp/test-cost-test.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
mkdir "$scratch/bin"

cat > "$scratch/bin/make" <<'MAKE'
#!/usr/bin/env bash
echo "Summary [   1.500s] 3 tests run: 3 passed, 0 skipped"
exit "$FAKE_MAKE_STATUS"
MAKE
# Pass input through the real tee so the log and stdout fill as usual. FAKE_TEE_NOLOG=1
# consumes the input without creating the log, as a log file that cannot be opened would.
cat > "$scratch/bin/tee" <<'TEE'
#!/usr/bin/env bash
if [[ ${FAKE_TEE_NOLOG:-0} == 1 ]]; then
    cat
else
    "$FAKE_REAL_TEE" "$@"
fi
exit "$FAKE_TEE_STATUS"
TEE
cat > "$scratch/bin/cargo" <<'CARGO'
#!/usr/bin/env bash
exit 0
CARGO
chmod +x "$scratch"/bin/*
export FAKE_REAL_TEE=$(command -v tee)
export PATH="$scratch/bin:$PATH"
export RUNNER_OS=Linux

fail() {
    printf 'test-ci-test-cost: %s\n' "$*" >&2
    exit 1
}

# run NAME MAKE_STATUS CAPTURE_STATUS [NOLOG]: runs the wrapper and sets rc, summary and out.
run() {
    name=$1
    summary=$scratch/$name.summary
    out=$scratch/$name.out
    : >"$summary"
    rc=0
    FAKE_MAKE_STATUS=$2 FAKE_TEE_STATUS=$3 FAKE_TEE_NOLOG=${4:-0} GITHUB_STEP_SUMMARY=$summary \
        bash "$root/.github/test-cost.sh" >"$out" 2>"$scratch/$name.err" || rc=$?
}

# expect NAME WANT_RC MAKE_EXIT CAPTURE_EXIT|none: checks the last run's exit and footer.
expect() {
    local name=$1 want_rc=$2 make_exit=$3 capture_exit=$4
    [[ $rc -eq $want_rc ]] || fail "$name: wrapper exited $rc, want $want_rc"
    grep -Eq "^Full make ci elapsed time including builds and other checks: [0-9]+s \(exit $make_exit\)\.$" "$summary" \
        || fail "$name: footer does not report make's exit $make_exit"
    if [[ $capture_exit == none ]]; then
        if grep -q 'log capture failed' "$summary"; then
            fail "$name: reports a log capture failure that did not happen"
        fi
    else
        grep -Fq "Test cost log capture failed (exit $capture_exit)" "$summary" \
            || fail "$name: log capture failure (exit $capture_exit) is not in the summary"
    fi
}

run normal 0 0
expect normal 0 0 none
grep -Fxq '| 1.500 | 3 | 0 |' "$summary" || fail "normal: nextest row missing"
grep -Fxq 'Summary [   1.500s] 3 tests run: 3 passed, 0 skipped' "$out" || fail "normal: make output not passed through"

run make-fails 42 0
expect make-fails 42 42 none

run capture-fails 0 1
expect capture-fails 1 0 1
grep -Fxq '| 1.500 | 3 | 0 |' "$summary" || fail "capture-fails: nextest row missing"
grep -Fxq 'Summary [   1.500s] 3 tests run: 3 passed, 0 skipped' "$out" || fail "capture-fails: make output not passed through"

run both-fail 42 1
expect both-fail 42 42 1

run both-fail-reversed 1 42
expect both-fail-reversed 1 1 42

run no-log 42 1 1
expect no-log 42 42 1
grep -Fxq 'No nextest timing available.' "$summary" || fail "no-log: missing-log fallback not written"
if grep -q awk "$scratch/no-log.err"; then
    fail "no-log: awk failed on the missing log: $(cat "$scratch/no-log.err")"
fi

echo 'test-ci-test-cost: ok'
