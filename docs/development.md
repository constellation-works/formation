---
type: guide
summary: The one command to run before handoff, and what to run after a change to help or output, request routing, docs or the npm package.
reader: a contributor who is about to hand off a change to Formation
question: what must I run before handoff, and what else does my kind of change need?
created_date: 2026-11-24
updated_date: 2026-12-13
last_validated: 2026-12-12
---

# Development

Before you hand off a change, run `make ci` from the repository root and make it pass; this page then says what else to run after each kind of change.

```sh
make ci
```

A **gate** is a check that must pass before handoff. `make ci` runs every gate, and it is what the CI workflow runs. Cargo commands in the Makefile use `--locked`, so a stale `Cargo.lock` fails the gate instead of being rewritten.

Changes integrate on `agent-main`. Publishing a release is a separate decision by the operator; see [Releasing Formation](../RELEASING.md).

## Contents

- [Set up your machine](#set-up-your-machine)
- [What `make ci` runs](#what-make-ci-runs)
- [After a change to help or output](#after-a-change-to-help-or-output)
- [After a change to request routing](#after-a-change-to-request-routing)
- [After a change to docs](#after-a-change-to-docs)
- [After a change to Rust source](#after-a-change-to-rust-source)
- [After a change to the npm package](#after-a-change-to-the-npm-package)
- [What CI adds](#what-ci-adds)

## Set up your machine

You need a Rust toolchain with Cargo, rustfmt and Clippy. `Cargo.toml` sets the minimum Rust version in `rust-version`. [ci.yml](../.github/workflows/ci.yml) pins the toolchain and the tool versions CI uses.

| Tool | Used for | If it is missing |
|---|---|---|
| cargo-nextest 0.9.145 or later | `make test` and `make goldens` | Locally a warning, then plain `cargo test`. That has no per-test timeouts and does not fail when no test matches. An installed nextest older than 0.9.145 warns and falls back the same way. A nextest whose config does not parse, or whose version check fails any other way, stops the target with that error and never falls back. In CI the gate fails |
| cargo-deny | `make deny`, the dependency policy | Locally a warning, and the check is skipped. In CI the gate fails |
| OpenSSL | The offline release and updater tests sign and verify fixture manifests with `openssl`. The default Linux and macOS tool paths supply it. |
| jq | The crate dependency check in `make structure` | The check stops with an error. It is never skipped |
| Python 3 | The doc and source-style scripts | The gate fails |
| Node.js | The npm package only; `make ci` does not use it | You cannot run the npm checks |

Install the two cargo tools with `cargo install cargo-nextest --locked` and `cargo install cargo-deny --locked`. `make test` and `make goldens` need cargo-nextest 0.9.145 or later (the `nextest-version` in `.config/nextest.toml`); an older install warns and falls back to plain `cargo test`, so update it with `cargo nextest self update`. `scripts/nextest-probe.sh` makes that call, and `scripts/test-nextest.sh` (in `make structure`) covers it. GitHub Actions sets `CI=true`. Set it yourself to make a missing tool fail locally, as it does there.

## What `make ci` runs

`make ci` runs the gates below in this order. When one fails, run just that target to iterate.

| Make target | What it checks |
|---|---|
| `fmt-check` | Rust formatting |
| `structure` | Crate layering, source style and test hygiene. See the list below |
| `standards-check` | The vendored standards in `docs/standards/` are unmodified |
| `docs-check` | The README, the shipped skill, the routing table, the usage refusal table (`scripts/check-usage-contracts.py`), the feature board and the docs index |
| `ci-lint` | Clippy with warnings denied, then the dependency policy in cargo-deny |
| `test` | All unit and integration tests, including the CLI tests, and doctests |
| `goldens` | Help and output match their stored copies |

`make ci-fast` runs the first four rows with no compile, plus two self-tests of the standards checks. Use it to iterate on a docs-only change, since it needs no compile. It skips the `ci-lint`, `test` and `goldens` rows, so it does not satisfy the handoff rule: every change, docs-only included, needs `make ci` to pass before handoff.

CI still runs `make ci` on Linux for a docs-only pull request; only the macOS job is skipped for it (see [What CI adds](#what-ci-adds)).

`structure` runs these checks:

- The architecture unit map matches the crates.
- Crate dependencies follow the direction in [ARCHITECTURE.md](../ARCHITECTURE.md).
- Every unit-test module is reachable.
- The terminal guard confirms which code owns standard output.
- The test-process guard counts bare child spawns in `crates/formation/tests/*.rs` and in the helpers under `crates/formation/tests/support/` (except the owner, `support/mod.rs`) against the per-file baseline in `scripts/test-processes-baseline.txt`.
- The source-style checks cover what rustfmt cannot: line width, imports and singular module names.
- No Orbit task ID, `ORB-` followed by digits, appears in a tracked file outside `docs/standards/`.

## After a change to help or output

A **golden** is the stored copy of a command's help or output that a test compares against. They live in `crates/formation/tests/goldens/`. After you change help text or output on purpose, regenerate them:

```sh
make goldens UPDATE=1
```

Then review every changed file with `git diff crates/formation/tests/goldens` before you commit. Without `UPDATE=1`, `make goldens` only compares and fails on a difference.

The usage-refusals golden is maintained by hand. Edit `crates/formation/tests/goldens/output/usage-refusals.txt`, then run `python3 scripts/check-usage-contracts.py --write` to refresh its table in `docs/usage.md`.

## After a change to request routing

Request routing decides which seat a request goes to. Its table in the [delegated-authority design](design/delegated-authority/2_design.md) is generated from a golden, so a routing change takes three steps:

1. Run `make goldens UPDATE=1`. The `request_routing_golden` test rewrites `crates/formation/tests/goldens/output/request-routing.txt`.
2. Run `python3 scripts/check-request-routing-docs.py --write`. It copies the golden into the design table.
3. Run `make docs-check`. It fails when the table and the golden differ.

[AGENTS.md](../AGENTS.md) lists the usage page, design and shipped skill to review with a routing change.

## After a change to docs

Every Markdown file in `docs/` and at the repository root, apart from the README and the agent files, opens with YAML frontmatter carrying `type` and a one-sentence `summary`. For each kind of edit, do what its row says:

| Edit | What to do |
| --- | --- |
| Edited a page | Set its `updated_date` to today. Never change `created_date` |
| Added or edited a guide | Its frontmatter also carries `reader` and `question`, one line each. Its first sentence answers the question. A guide past 1,200 words has a contents list |
| Changed a page's title or `summary`, or added or removed a page | Run `make docs-index`. It regenerates `docs/INDEX.md`; do not edit that file by hand |
| Added a feature folder under `docs/design/`, or changed the `owner`, `next`, `stage` or `title` in a feature's `1_overview.md` | Run `make feature-board`. It regenerates `docs/design/FEATURES.md` |
| Any change to docs | Run `make docs-check`. It fails when the index or the board is stale |

Do not edit `docs/standards/`. It is a read-only copy; `make standards-check` fails when it changes.

## After a change to Rust source

Run `make fmt` to format. The source-style checks cover what rustfmt cannot, such as line width and import grouping. `make structure` runs them; to run only them, run:

```sh
./scripts/check-source-style.sh
python3 -I scripts/check-source-style.py names
```

The `source_style` integration test covers only an older subset (blank lines, line width, one module per `use`, `rustfmt::skip` comments, and file names), not import grouping.

The store tests also check that a new room's table names are singular, except `seats` and `messages`.

## After a change to the npm package

The package under `npm/` needs Node.js 18 or later, which `make ci` does not provision. `make ci` does not run its checks either, so run them yourself:

```sh
npm test --prefix npm
scripts/smoke-npm-install.sh --local-package-check
```

The first command runs the fixture tests. Their wrapper tests use a POSIX-sh script in place of the native binary, and their installer tests replace downloads with a Node stand-in. The second command packs the package, installs it into a temporary prefix and drives it.

The package version must equal the workspace version in `Cargo.toml`. Both commands check it.

## What CI adds

CI runs `make ci` on Linux for every pull request and every push to `main` or `agent-main`. macOS runs on every such push and on every pull request that is not docs-only.

The [workflow](../.github/workflows/ci.yml) classifies a pull request as docs-only when its nonempty changed-file list contains only paths under `docs/`, Markdown files at the repository root, or Markdown files under `npm/`. A change under `plugin/` counts as code because the binary embeds it. If change detection fails or cannot determine a docs-only result, macOS runs. The [pinned condition check](../scripts/test-ci-docs-only.sh) covers these selection cases.

For a docs-only pull request, GitHub skips the macOS job rather than reporting it as passed (STD-04 §R15). CI sets `STANDARDS_STRICT=1`, so a missing `docs/standards/` fails.

Branch pushes share one native queue, so a newer push can supersede a pending macOS job. The [same check](../scripts/test-ci-docs-only.sh) models that queue and the isolated manual run that [RELEASING.md](../RELEASING.md) uses to recover the preparation commit. `scripts/verify-release-ci.sh` accepts a commit only when one push or manual run on that exact SHA passed both jobs.

The `smoke npm install` workflow runs on a pull request that touches `npm/`, its own workflow file, `Cargo.toml`, `examples/roster.json` or `scripts/smoke-npm-install.sh`. It runs the two commands above, then `scripts/smoke-npm-install.sh --self-test`, on Linux and macOS.
