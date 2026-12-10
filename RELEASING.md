---
type: guide
summary: Operator procedure for validating and publishing a Formation release from a reviewed commit.
created_date: 2026-11-29
updated_date: 2026-12-10
last_validated: 2026-12-10
---

# Releasing Formation

To publish a release, validate the reviewed commit, push a version tag, publish the GitHub draft the tag creates, then publish the npm package.

Each step below has one action and says what to check before you go on. The release steps are numbered 1 to 25 across three parts.

## Contents

- [Before you start](#before-you-start)
- [Validate the candidate](#validate-the-candidate), steps 1 to 9
- [Publish after confirmation](#publish-after-confirmation), steps 10 to 17
- [Publish to npm](#publish-to-npm), steps 18 to 25
- [Install](#install), for someone installing a release

## Before you start

Publication is an operator action. Preparing a release does not create a tag or a GitHub release.

Settle these before step 1:

- Choose a version that no earlier release uses.
- Identify the final reviewed commit on `agent-main` in the release handoff. Use that exact commit.
- Confirm that commit and its CI before you tag it.

### What this page cannot check

The repository confirms the local manifests, the workflow wiring and the command behavior below. It cannot confirm four things, so check them at release time and record the result:

- A commit's live CI result.
- A commit's approval state.
- Whether a release is already published.
- Your access to the npm registry.

## Validate the candidate

1. Fetch `agent-main` and check out the exact reviewed commit. Check that `git status --short` prints nothing and that `git rev-parse HEAD` matches the approved SHA.
2. Confirm that hosted CI is green on Linux and macOS for that SHA.
3. Check that the proposed version appears in every file below. Resolve any discrepancy before you release.
   - `Cargo.toml`
   - all three Formation entries in `Cargo.lock`: `formation`, `formation-core` and `formation-store`
   - `plugin/.claude-plugin/plugin.json`
   - `plugin/.codex-plugin/plugin.json`
   - `plugin/plugin.json`
   - `npm/package.json`
4. Run the full gate. `CI=true` makes a missing tool fail instead of warn, and `STANDARDS_STRICT=1` makes missing vendored standards fail. Check that it exits 0.

   ```sh
   CI=true STANDARDS_STRICT=1 make ci
   ```

5. Build the release binary. Check that the build succeeds.

   ```sh
   cargo build --locked --release --bin formation
   ```

6. Run `target/release/formation` in an isolated home and room, so it never touches your own. `FORMATION_HOME` sets the base directory, which defaults to `~/.formation`. Check four things: the binary version, the help output, the roster and mail.
7. Verify the plugin manifests and check which provider hosts are available. Record every live check that you did not run.
8. Verify the terminal behavior described in [terminal output](docs/design/terminal-output/4_decisions.md). It has five parts to check:
   - the 80-column table
   - stderr behavior
   - both approved fixed-column exceptions
   - omission notices
   - complete JSON values
9. Review the changelog and the compatibility disposition with the admiral. The changelog is [CHANGELOG.md](CHANGELOG.md).

## Publish after confirmation

Work from the same clean checkout, with the approved version and SHA.

**Never move an existing tag.** If the tag already exists, stop and resolve the collision with the admiral.

10. Create the tag, replacing `X.Y.Z` with the version. Check that it exists locally.

    ```sh
    git tag -a vX.Y.Z -m 'Formation vX.Y.Z'
    ```

11. Push the tag. This starts the [release workflow](.github/workflows/release.yml).

    ```sh
    git push origin vX.Y.Z
    ```

12. Wait for the workflow to build and smoke-test the installer on all four native targets. Check that all four are green:
    - `aarch64-apple-darwin`
    - `x86_64-apple-darwin`
    - `aarch64-unknown-linux-gnu`
    - `x86_64-unknown-linux-gnu`
13. Open the GitHub draft the workflow created. Check that it holds `install.sh` and, for each target, one `formation-<target>` binary and one matching `.sha256` file. That is nine assets, eight of them binaries and checksums.
14. Confirm that the tag resolves to the approved SHA. The command must print that SHA.

    ```sh
    git rev-parse 'vX.Y.Z^{commit}'
    ```

15. Download each binary and verify its SHA-256 against its `.sha256` file. The sidecar holds only the digest. The command prints `ok` for a matching pair.

    ```sh
    test "$(shasum -a 256 < formation-<target> | cut -d ' ' -f 1)" = "$(cat formation-<target>.sha256)" && echo ok
    ```

16. Replace the draft's generated notes with the version's section of [CHANGELOG.md](CHANGELOG.md). Review the draft, then publish it.
17. Smoke-test `install.sh` from the published release, using a disposable install directory. Check that the installed binary reports the release version.

    ```sh
    FORMATION_INSTALL_DIR="$(mktemp -d)" sh install.sh vX.Y.Z
    ```

No Homebrew workflow or artifact exists in this checkout. This guide keeps Homebrew distribution deferred.

npm follows the published release. Go on to [Publish to npm](#publish-to-npm).

## Publish to npm

The package `@orbit-tools/formation` is a proxy and carries no binary. Its postinstall downloads `formation-<target>` and `formation-<target>.sha256` from the GitHub Release whose tag is `v` plus the package version. It checks the digest and installs nothing on a mismatch, a missing asset or an unsupported platform.

The package version is therefore the release tag, and a package version never installs any other release. Keep each npm version aligned with its published GitHub release.

### Before you publish

npm publication is an operator action. No CI job publishes.

- You need write access to the `@orbit-tools` scope. Be ready for any 2FA challenge the account sets.
- The manifest sets `publishConfig.access` to `public` for the scoped package.
- This checkout cannot verify account permissions or current npm 2FA requirements. Confirm them with the registry first.
- Whether npm versions are immutable is registry policy, and this checkout cannot verify it. Confirm the current policy first.

Do the steps in order, each after the previous one.

### Check, then publish

18. Confirm that the GitHub Release for the version is published, not a draft, and lists all eight binary and checksum assets. See [Publish after confirmation](#publish-after-confirmation). **npm must never be ahead of its release.**
19. Work from a clean checkout of the reviewed commit. Confirm that `npm/package.json`, `Cargo.toml` and the tag agree.

Steps 20 to 23 are the pre-publish checks. None of them publishes the package. Check that each one passes before you go on to step 24.

20. Run the npm fixture tests.

    ```sh
    npm test --prefix npm
    ```

21. Pack the candidate and drive it with a fixture binary.

    ```sh
    scripts/smoke-npm-install.sh --local-package-check
    ```

22. Build the release binary, then drive it through the packed candidate.

    ```sh
    cargo build --locked --release --bin formation
    scripts/smoke-npm-install.sh --local-binary-check target/release/formation
    ```

23. Rehearse the publish. Check that it lists the package files and publishes nothing.

    ```sh
    (cd npm && npm publish --dry-run)
    ```

24. **Live write: this is the first step that publishes to the npm registry.** Run it only after steps 20 to 23 pass. Publish from `npm/` as an authorized publisher. Complete any registry 2FA challenge if prompted.

    ```sh
    (cd npm && npm publish)
    ```

### Smoke the published package

25. In GitHub, open Actions, then `smoke npm install`, then **Run workflow**. Enter the version in `version`, as `MAJOR.MINOR.PATCH`, for example `0.1.0`. Check that every job is green.

The job installs the published package on four runners: macOS and Linux, arm64 and x86_64. On each it checks three things:

- the binary version
- the binary's SHA-256 against the release sidecar
- a roster check

This first live smoke must be green.

Run it only after you publish. An earlier run cannot find the package version. Tags and schedules never trigger it. Pull requests run a separate local fixture job instead.

### If the smoke is red

If the registry will not replace a published version, fix forward with a patch release. Use `npm deprecate` for a broken version.

Pull-request changes under `npm/` already run the fixture tests and the local package check.

## Install

This part is for someone installing a release, not for the operator publishing it. There are three routes.

### From a checkout, with the plugins

1. Clone the repository and check out the release tag, such as `vX.Y.Z`.
2. Have Rust 1.89 or newer, Git, Make, jq, Codex and Claude Code available.
3. Run `make update-plugins`. It builds the locked release CLI and installs the Claude and Codex plugins. It also installs the Antigravity plugin when `agy` is on `PATH`.
4. Keep the checkout in place, and open new client chats to load the hooks.

See [usage](docs/usage.md#plugin-package) for provider requirements and limits.

### The CLI only, from the release

Download `install.sh` from the release and run it with the release tag. It downloads the version-pinned binary for your platform and verifies its SHA-256.

```sh
sh install.sh vX.Y.Z
```

It installs to `$HOME/.local/bin`. Set `FORMATION_INSTALL_DIR` to choose another destination.

### The CLI only, from a checkout

Run `make install` from the tagged checkout. It builds the locked release binary and copies it to `~/.cargo/bin`. Set `INSTALL_BIN_DIR` to choose another destination.
