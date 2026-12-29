---
type: guide
summary: The one command to run before handoff, and what to run after a change to help or output, request routing, docs or the npm package.
reader: a contributor who is about to hand off a change to Formation
question: what must I run before handoff, and what else does my kind of change need?
created_date: 2026-11-24
updated_date: 2026-12-29
last_validated: 2026-12-12
---

# Development

Before you hand off a change, run `make ci` from the repository root and make it pass; this page then says what else to run after each kind of change.

```sh
make ci
```

A **gate** is a check that must pass before handoff. `make ci` runs every gate, and full CI runs it. The Cargo build, test and clippy commands in the Makefile use `--locked`, so a stale `Cargo.lock` fails the gate instead of being rewritten.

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
| `standards-check` | The vendored standards in `docs/standards/` are unmodified and their checks pass, including shared Rust layout (STD-12 R12, R13, R16, R19, R21, R22, R26 and R27) via `sh docs/standards/check.sh` |
| `docs-check` | Project document dates, the README, the shipped skill, the routing table, the usage refusal table (`scripts/check-usage-contracts.py`), the STD-09 prose ratchet, the feature board and the docs index |
| `ci-lint` | Clippy with warnings denied, then the dependency policy in cargo-deny |
| `test` | All unit and integration tests, including the CLI tests, and doctests |
| `goldens` | Help and output match their stored copies |

`make ci-fast` runs the first four rows with no compile, plus two self-tests of the standards checks. Use it to iterate on a docs-only change, since it needs no compile. It skips the `ci-lint`, `test` and `goldens` rows, so it does not satisfy the handoff rule: every change, docs-only included, needs `make ci` to pass before handoff.

See [What CI adds](#what-ci-adds) for hosted check selection.

`structure` runs these checks:

- The architecture unit map matches the crates, and each unit's production code imports only the units and external crates its `may import` sentence names.
- Crate dependencies follow the direction in [ARCHITECTURE.md](../ARCHITECTURE.md). Both CI runners check the source tree. The dependency checker’s full set of import fixtures runs on Linux in GitHub Actions and on all platforms locally.
- Every unit-test module is reachable.
- The terminal guard confirms which code owns standard output.
- The test-process guard counts bare child spawns in `crates/formation/tests/*.rs` and in the helpers under `crates/formation/tests/support/` (except the owner, `support/mod.rs`) against the per-file baseline in `scripts/test-processes-baseline.txt`.
- The singular-name check (`python3 -I scripts/check-source-style.py names`) enforces STD-12 R1; `standards-check` runs the shared Rust layout checks via `sh docs/standards/check.sh`.
- No Orbit task ID, `ORB-` followed by digits, appears in a tracked file outside `docs/standards/`.
- The self-tests of the CI and release helpers, such as `scripts/test-release.sh` and `scripts/test-nextest.sh`.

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

Every Markdown file in `docs/` and at the repository root, apart from the root `README.md`, the agent files, `CHANGELOG.md`, the generated `docs/design/FEATURES.md`, the feature folders and templates under `docs/design/`, and the vendored `docs/standards/`, opens with YAML frontmatter carrying `type` and a one-sentence `summary`. For each kind of edit, do what its row says:

| Edit | What to do |
| --- | --- |
| Edited a page | Set its `updated_date` to today in UTC. Never change `created_date` |
| Added or edited a guide | Its frontmatter also carries `reader` and `question`, one line each. Its first sentence answers the question. A guide past 1,200 words has a contents list |
| Changed a page's title or `summary`, or added or removed a page | Run `make docs-index`. It regenerates `docs/INDEX.md`; do not edit that file by hand |
| Added a feature folder under `docs/design/`, or changed the `owner`, `next`, `stage` or `title` in a feature's `1_overview.md` | Run `make feature-board`. It regenerates `docs/design/FEATURES.md` |
| Any change to docs | Run `make docs-check`. It fails when the index or the board is stale |

`make docs-check` runs the date fixtures and `scripts/check-doc-frontmatter.py`.
Project Markdown with frontmatter needs valid `created_date` and `updated_date`
values in `YYYY-MM-DD` format. Remove legacy `created`, `updated` and `last_updated`
keys. Only design templates under `docs/design/_templates/` may use literal
`YYYY-MM-DD` placeholders. The release changelog, vendored standards and shipped
skill manifest have separate checks.

The checker compares the working tree with the merge base of `HEAD` and
`origin/agent-main`, `agent-main` or `HEAD~1`, in that order. It rejects a changed
creation date or a content edit (body, title, summary or other frontmatter) with an
unchanged update date, unless that update date is already today in UTC. Without
history it checks fields only. To choose
a base, run `FORMATION_DOC_BASE=<commit> make docs-check` or pass `--base <commit>`
to the checker. An explicit base must resolve.

The Linux (docs-only and full) and macOS jobs fetch full history. For a pull
request merge, CI verifies that the second parent is the submitted head and
sets `FORMATION_DOC_BASE` to the first parent. This excludes changes already
on the base branch even if the event names an earlier commit. A direct head
checkout uses the event base. A normal push uses the preceding push commit when
available, including a merge commit. A forced push leaves `FORMATION_DOC_BASE`
unset.

`make docs-check` also runs `scripts/check-doc-prose.py`, a ratchet on the STD-09 word caps (§R39) and contents lists (§R36), with its fixtures. The vendored checker only warns; the ratchet fails on a new or longer block over its cap, and on a new or larger gap in a long page's contents list.

`scripts/doc-prose-baseline.txt` records the debt the pages already had. Fix the page rather than add or raise a row. When the check reports an improvement, lower that page's rows. When you rename a page, move its rows.

Do not edit `docs/standards/`. It is a read-only copy; `make standards-check` fails when it changes.

## After a change to Rust source

Run `make fmt` to format. `make standards-check` runs the shared Rust layout checks (blank lines, line width, imports, `rustfmt::skip` comments, item and member ordering, and `super::super`), and `make structure` runs the singular-name check (STD-12 R1); to run them directly, run:

```sh
sh docs/standards/check.sh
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

On a pull request or an `agent-main` push, the Linux CI job runs documentation and standards checks without compiling when the entire diff qualifies under [the prose allowlist](../.github/ci_docs.py). Examples include design notes, the documentation index and visible Markdown files directly under `wiki/` with names made of letters, digits, underscores, dots and hyphens. The check inspects both sides of moves and rejects binary files, symlinks and executable modes.

A push also needs a successful push run of the same workflow at the previous branch tip. Missing evidence keeps the full push checks. Documentation runs skip native builds and any minimum Rust version job. Manual runs keep full coverage. A closed pull request runs no job.

Before tagging, verify both platforms on the exact candidate, dispatching full CI if necessary.

For pull requests outside the prose allowlist, the workflow's `changes` job also checks portability. It compares the pull request's base commit with the commit CI checks out, and it prints `portable=true` only when every changed path is one of:

- a Markdown file at the repository root, directly in `npm/`, or anywhere under `docs/`;
- a Rust file under `crates/*-core/src/app/` or `crates/*-core/src/format/`, under `crates/cw-base/src/`, or under a crate's `tests/` or `src/tests/` directory.

Each path must be a regular, non-executable file. A Rust file also qualifies only when it has no NUL byte, and when neither its path nor its text, before or after the change, contains one of the detector's risk words, such as platform or process names, file-system and environment access, or `unsafe`. A rename counts as both of its paths. The `detect` step in the workflow holds the full list, and the [pinned condition check](../scripts/test-ci-docs-only.sh) covers these selection cases.

Some examples:

- `docs/guide.md`, `README.md` or `npm/README.md` is portable, so macOS is skipped.
- A new test file such as `crates/formation/tests/math.rs` is portable while its text is plain Rust. Adding `use std::fs;` to it makes it not portable.
- `Cargo.toml`, `crates/formation/src/output/mail.rs`, and a non-Markdown file under `docs/` such as `docs/standards/check.sh` are not portable, so macOS runs.

macOS also runs when change detection fails or times out, and when a pull request changes no path.

For a portable pull request, GitHub skips the macOS job rather than reporting it as passed (STD-04 §R15). CI sets `STANDARDS_STRICT=1`, so a missing `docs/standards/` fails.

Pushes to one branch share a native concurrency group, which holds one running macOS job and one pending job. A newer push replaces the pending job, so the superseded commit gets no macOS result. The Linux job stays per commit. Each manual run has its own group, which is why [RELEASING.md](../RELEASING.md) recovers a superseded commit with a manual run on a temporary branch. The [same check](../scripts/test-ci-docs-only.sh) models that queue. `scripts/verify-release-ci.sh` accepts a commit only when one push or manual run on that exact SHA passed both jobs.

The [smoke npm install workflow](../.github/workflows/smoke-npm-install.yml) has two jobs. Neither starts on a closed pull request.

- **Local candidate.** A pull request that touches `npm/`, the workflow file, `Cargo.toml`, `examples/plan.json` or `scripts/smoke-npm-install.sh` runs it on `ubuntu-22.04` only. A manual run with a blank `version` input runs it on `ubuntu-22.04`, `macos-15` and `macos-15-intel`. Each runner runs the fixture tests and `--local-package-check` from above, then `scripts/smoke-npm-install.sh --self-test`.
- **Published.** A manual run with a `version` input (`MAJOR.MINOR.PATCH`) skips the local candidate and runs `scripts/smoke-npm-install.sh VERSION` on `macos-15`, `macos-15-intel`, `ubuntu-22.04` and `ubuntu-22.04-arm`. It installs that npm version and checks the GitHub Release binary it downloads. It runs neither the fixture tests nor the self-test. A tag push or a schedule never starts it, so it cannot race an npm publish.
