---
type: guide
summary: Operator procedure for validating and publishing a Formation release from a reviewed commit.
created_date: 2026-11-29
updated_date: 2026-11-29
---

# Releasing Formation

Publication is an operator action. Preparation does not create a tag or a
GitHub release. The first candidate is `v0.1.0`; confirm the final reviewed
commit on `agent-main` and its CI before tagging. Use the exact commit
identified in the release handoff.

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
git tag -a v0.1.0 -m 'Formation v0.1.0'
git push origin v0.1.0
```

The tag push runs the [release workflow](.github/workflows/release.yml). Wait for all four native builds and installer smoke tests: `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, and `x86_64-unknown-linux-gnu`. The workflow creates a GitHub draft with `install.sh`, one `formation-<target>` binary and one matching `.sha256` per target. Confirm the tag resolves to the approved SHA, check all eight binary and checksum assets and verify each SHA-256 against its downloaded binary. Review the draft and replace its generated notes with the version's section of [CHANGELOG.md](CHANGELOG.md). Publish the draft after review, then smoke-test `install.sh` from the published release using a disposable `FORMATION_INSTALL_DIR` and confirm the binary version. Do not move an existing tag; resolve a collision with Daniel. Homebrew and npm follow the published release; see [Publish to Homebrew](#publish-to-homebrew). For npm, see [Publish to npm](#publish-to-npm).

## Publish to Homebrew

A tap update is an operator action, after the matching stable GitHub Release is
public. The workflow uses read-only access and stages a formula and patch; it
never pushes to the tap. To publish, the operator needs write access to
`constellation-works/homebrew-tap` (or a fork and permission to open a PR).
If automation is later given access, use an operator-owned, repository-scoped
credential with contents write and pull requests write; do not put it in the
repository or grant it to this read-only workflow.

1. Run Actions → **Homebrew formula** → **Run workflow** on the reviewed
   Formation commit with the exact published stable tag, including `v`. Both
   native macOS smoke jobs must pass before the artifact is staged. The
   generator checks the public release and both binary SHA-256 sidecars.
2. Download the `homebrew-formula` artifact and review `formation.patch` and
   `Formula/formation.rb` against the release assets. In a temporary checkout
   of `constellation-works/homebrew-tap`, copy the formula to
   `Formula/formation.rb`. If unchanged, no update is needed. Otherwise commit
   on a branch and open a tap PR; have it reviewed and merged using the tap's
   normal policy. Do not publish an update for a draft or prerelease.
3. For the first live update, after the tap PR merges, on both Apple Silicon
   and Intel Macs run `brew update`, `brew tap constellation-works/tap`,
   `brew install constellation-works/tap/formation`, and
   `brew test constellation-works/tap/formation`. Confirm `formation --version`
   equals the release version and record the results with the tap PR. The
   release's `install.sh` remains the Linux route.

For a local dry run, use `scripts/test-homebrew-formula.sh` for fixtures, then
`mkdir -p Formula && scripts/render-homebrew-formula.sh vX.Y.Z > Formula/formation.rb`
from the Formation checkout; copy the result to a throwaway tap for review. The renderer writes nothing until all inputs pass.

## Publish to npm

The `@orbit-tools/formation` package is a proxy: it carries no binary. Its postinstall downloads `formation-<target>` and `formation-<target>.sha256` from the GitHub Release whose tag is `v` plus the package version, checks the digest and installs nothing on a mismatch, a missing asset or an unsupported platform. The version is therefore the release tag, and a package version never installs any other release. npm publication is an operator action; no CI job publishes.

Operator decisions, to confirm before the first public publish:

- **Name.** Recommended: `@orbit-tools/formation`. The `@orbit-tools` scope already carries Orbit's package, `@orbit-tools/formation` was unclaimed on 2026-11-29, the unscoped `formation` belongs to another publisher, and `@constellation-works` is not an npm scope. A different name changes only `name` in `npm/package.json` and the commands in the READMEs.
- **Access.** Publish rights on the chosen scope and its one-time password. The manifest sets `publishConfig.access` to `public`, which a scoped package needs.
- **First version.** Recommended: `0.1.0`, the version of the verified `v0.1.0` release. The tag predates `npm/`, and a tag never moves, so publish from the reviewed `agent-main` commit that carries `npm/` and whose workspace version is still `0.1.0`. Choose `0.1.1` instead if the npm files must also sit in a release tag.

Sequence, each step after the previous one:

1. Confirm the GitHub Release for the version is published, not a draft, and lists all eight binary and checksum assets (see [Publish after confirmation](#publish-after-confirmation)). npm must never be ahead of its release.
2. From a clean checkout of the reviewed commit, confirm `npm/package.json`, `Cargo.toml` and the tag agree, then run the pre-publish evidence, none of which needs the registry:

   ```sh
   npm test --prefix npm
   scripts/smoke-npm-install.sh --local-package-check
   cargo build --locked --release --bin formation
   scripts/smoke-npm-install.sh --local-binary-check target/release/formation
   cd npm && npm publish --dry-run
   ```

3. Publish from `npm/`, supplying the one-time password when prompted:

   ```sh
   cd npm && npm publish
   ```

4. Run Actions → `smoke npm install` → **Run workflow** with the version in `version`. It installs the published package on macOS and Linux, arm64 and x86_64, and checks the binary version, its SHA-256 against the release sidecar, and a roster check. This first live smoke must be green. It is not triggered by tags or a schedule, so it cannot fail for a package that is not yet published.

npm versions are immutable. If the smoke is red, do not republish the version: fix forward with a patch release, and use `npm deprecate` for a broken version. Pull-request changes under `npm/` run the fixture tests and the local package check.

## Install

Clone the repository and check out the release tag. With Rust 1.89 or newer,
Git, Make, jq, Codex and Claude Code available, run `make update-plugins`.
It builds the locked release CLI, installs the Claude and Codex plugins, and
installs Antigravity when `agy` is available. Keep the checkout in place and
open new client chats to load hooks. For CLI-only use, download `install.sh` from the release and run `sh install.sh v0.1.0`; it downloads the version-pinned platform binary and verifies its SHA-256. Set `FORMATION_INSTALL_DIR` to select the destination. Alternatively run `make install` from the tagged checkout.
See [usage](docs/usage.md#plugin-package) for provider requirements and limits.
