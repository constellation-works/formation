---
type: guide
summary: Toolchain, the make gates to run before handoff, and how to refresh goldens and the feature board.
created_date: 2026-11-24
updated_date: 2026-12-06
---

# Development

Use a Rust toolchain with Cargo, rustfmt and Clippy. The GitHub Actions workflow pins the CI toolchain and tool versions. The local gates also use jq, Python 3, cargo-nextest and cargo-deny.

Run `make ci` from the repository root. It checks formatting, crate dependencies, the architecture unit map, tests, stdout ownership, vendored standards, documentation, Clippy, dependency policy, CLI integration tests and output goldens. The `structure` gate runs the architecture-map check with the dependency direction, test-module, test-process and terminal guards. The test-process guard ratchets bare child spawns in `crates/formation/tests/` against the per-file baseline in `scripts/test-processes-baseline.txt`. After an intentional help or output change, run `make goldens UPDATE=1` and review the generated files. Regenerate the design board with `make feature-board` and the documentation index with `make docs-index`; `make docs-check` fails when either is stale. The request-routing table in the delegated-authority design comes from the `request_routing_golden` test: after a routing change run `make goldens UPDATE=1`, then `python3 scripts/check-request-routing-docs.py --write`; `make docs-check` fails when the design table differs from the golden. Cargo commands use the committed lockfile. CI runs on Linux and macOS.

The source-style integration test parses Rust files to check spacing, imports, names and line width alongside stable rustfmt and Clippy. Run it alone with `cargo test --locked -p formation --test source_style`. The store integration tests check names against the live SQLite schema.

The npm package under `npm/` needs Node.js, which `make ci` does not provision; its wrapper tests run a POSIX-sh stand-in for the native binary, and its installer tests replace downloads with a Node transport stand-in. The package has its own checks, which `make ci` does not run: `npm test --prefix npm` runs the fixture tests and `scripts/smoke-npm-install.sh --local-package-check` packs and drives the candidate. The `smoke npm install` workflow runs both on pull requests that touch `npm/`.

Agent integration work targets `agent-main`. Release publication is a separate operator decision.
