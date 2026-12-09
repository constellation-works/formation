---
type: guide
summary: Operator procedure for validating and publishing a Formation release from a reviewed commit.
created_date: 2026-11-29
updated_date: 2026-12-09
---

# Releasing Formation

Publication is an operator action. Preparation does not create a tag or a
GitHub release. For each new release, choose an unused version and confirm
the final reviewed commit on `agent-main` and its CI before tagging. Use the
exact commit identified in the release handoff.

Repository sources confirm the local manifests, workflow wiring and command
behavior below; they cannot confirm a commit's live CI or approval state, an
already-published release, or an operator's registry access. Complete and
record those checks at release time.

## Validate the candidate

1. Fetch `agent-main`, check out the exact reviewed commit, and check
   `git status --short` is empty and `git rev-parse HEAD` matches the approved
   SHA. Confirm hosted Linux and macOS CI for that SHA.
2. Check `Cargo.toml`, all three Formation entries in `Cargo.lock`,
   `plugin/.claude-plugin/plugin.json`, `plugin/.codex-plugin/plugin.json`,
   `plugin/plugin.json` and `npm/package.json` agree with the proposed version. Resolve any
   discrepancy before release.
3. Run `CI=true STANDARDS_STRICT=1 make ci` and
   `cargo build --locked --release --bin formation`. Check the binary version,
   help, roster and mail in an isolated home and room. Verify the plugin
   manifests and available provider hosts; record live checks not run.
4. Verify the 80-column table and stderr behavior described in
   [terminal output](docs/design/terminal-output/4_decisions.md), including
   both approved fixed-column exceptions, omission notices and complete JSON values. Review
   the changelog and compatibility disposition with Daniel.

## Publish after confirmation

From that same clean checkout, with the approved version and SHA:

```sh
git tag -a vX.Y.Z -m 'Formation vX.Y.Z'
git push origin vX.Y.Z
```

The tag push runs the [release workflow](.github/workflows/release.yml). Wait for
all four native builds and installer smoke tests: `aarch64-apple-darwin`,
`x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, and
`x86_64-unknown-linux-gnu`. The workflow creates a GitHub draft with
`install.sh`, one `formation-<target>` binary and one matching `.sha256` per
target. Confirm the tag resolves to the approved SHA, check all eight binary
and checksum assets and verify each SHA-256 against its downloaded binary.
Review the draft and replace its generated notes with the version's section of
[CHANGELOG.md](CHANGELOG.md). Publish the draft after review, then smoke-test
`install.sh` from the published release using a disposable
`FORMATION_INSTALL_DIR` and confirm the binary version. Do not move an existing
tag; resolve a collision with Daniel. No Homebrew workflow or artifact is
present in this checkout; this guide keeps Homebrew distribution deferred.
npm follows the published release; see [Publish to npm](#publish-to-npm).

## Publish to npm

The manifest names `@orbit-tools/formation`; the package is a proxy and carries
no binary. Its postinstall downloads `formation-<target>` and
`formation-<target>.sha256` from the GitHub Release whose tag is `v` plus the
package version, checks the digest and installs nothing on a mismatch, a
missing asset or an unsupported platform. The version is therefore the release
tag, and a package version never installs any other release. npm publication
is an operator action; no CI job publishes.

Publishing versions remains an operator action; keep each npm version aligned
with its published GitHub release.

The publisher needs write access to the `@orbit-tools` scope and must satisfy
any 2FA challenge configured for the account. The manifest sets
`publishConfig.access` to `public` for the scoped package. This checkout cannot
verify account permissions or current npm 2FA requirements; confirm them with
the registry before publishing.

Sequence, each step after the previous one:

1. Confirm the GitHub Release for the version is published, not a draft, and lists all eight binary and checksum assets (see [Publish after confirmation](#publish-after-confirmation)). npm must never be ahead of its release.
2. From a clean checkout of the reviewed commit, confirm `npm/package.json`,
   `Cargo.toml` and the tag agree, then run the pre-publish checks. These
   commands do not publish the npm package:

   ```sh
   npm test --prefix npm
   scripts/smoke-npm-install.sh --local-package-check
   cargo build --locked --release --bin formation
   scripts/smoke-npm-install.sh --local-binary-check target/release/formation
   cd npm && npm publish --dry-run
   ```

3. Publish from `npm/` as an authorized publisher, completing any registry
   2FA challenge if prompted:

   ```sh
   cd npm && npm publish
   ```

4. Run Actions → `smoke npm install` → **Run workflow** with the version in
   `version`. The manual-dispatch job installs the published package on macOS
   and Linux, arm64 and x86_64, and checks the binary version, its SHA-256
   against the release sidecar, and a roster check. This first live smoke must
   be green. Tags and schedules do not trigger it; dispatch this job only
   after publication, since an earlier run cannot find the package version.
   Pull requests run the separate local fixture job.

Whether npm versions are immutable is registry policy and is unverified from
this checkout; confirm the current policy before publishing. If the registry
will not replace a published version and the smoke is red, fix forward with a
patch release, and use `npm deprecate` for a broken version. Pull-request
changes under `npm/` run the fixture tests and the local package check.

## Install

Clone the repository and check out the release tag, such as `vX.Y.Z`. With
Rust 1.89 or newer,
Git, Make, jq, Codex and Claude Code available, run `make update-plugins`.
It builds the locked release CLI, installs the Claude and Codex plugins, and
installs Antigravity when `agy` is available. Keep the checkout in place and
open new client chats to load hooks. For CLI-only use, download `install.sh`
from the release and run `sh install.sh vX.Y.Z`; it downloads the
version-pinned platform binary and verifies its SHA-256. Set
`FORMATION_INSTALL_DIR` to select the destination. Alternatively run
`make install` from the tagged checkout.
See [usage](docs/usage.md#plugin-package) for provider requirements and limits.
