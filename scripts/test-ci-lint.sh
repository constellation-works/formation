#!/usr/bin/env bash
# Regression fixture for `make ci-lint`; see scripts/test-ci-lint.py for the
# fixture itself. Exercise its process cleanup before the lint-order cases.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
python3 -I "$root/scripts/test-ci-lint-termination.py"
exec python3 -I "$root/scripts/test-ci-lint.py" "$@"
