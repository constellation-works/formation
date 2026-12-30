#!/usr/bin/env bash
# Regression fixture for `make ci-lint`; see scripts/test-ci-lint.py for the
# fixture itself. The driver waits in-process with deadlines and child
# ownership (STD-03 section R17), so this entry point only forwards to it.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
exec python3 -I "$root/scripts/test-ci-lint.py" "$@"
