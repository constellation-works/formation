---
type: guide
summary: Operator procedure for validating, publishing and promoting a Formation release from a reviewed commit.
created_date: 2026-11-29
updated_date: 2026-12-12
last_validated: 2026-12-12
---

# Releasing Formation

To ship a Formation release, land a preparation pull request on `agent-main`, push a version tag on its merged commit so CI verifies and automatically publishes the GitHub Release, publish the npm package, then promote the exact tagged commit to `main` through a merge-commit pull request.

Publication and promotion are separate operations. Each step below names one action and what to check before moving on.

## Contents

- [Branches](#branches)
- [Before you start](#before-you-start)
- [Prepare and validate the candidate](#prepare-and-validate-the-candidate)
- [Tag and publish the GitHub release](#tag-and-publish-the-github-release)
- [Publish to npm](#publish-to-npm)
- [Promote to main](#promote-to-main)
- [Install](#install)

## Branches

- `agent-main` is the development branch. Normal releases are prepared and tagged here.
- `main` is the production branch. It receives only promotion merge commits from verified release tags (and documented hotfixes).
- If `origin/main` does not exist yet on a repository that has shipped only from `agent-main`, a repository admin must bootstrap `origin/main` at the last released tag before the first promotion PR.

## Before you start

Tagging, npm publication and promotion merges are operator actions. Preparing a release PR does not create a tag, publish a release or modify `main`.

Settle these before step 1:

- Choose a version that no earlier release uses.
- Land a preparation pull request into `agent-main` that updates the version files, `Cargo.lock` and [CHANGELOG.md](CHANGELOG.md), and confirm all required checks pass on its merged commit before tagging.
- Confirm your npm publish access for `@orbit-tools` and GitHub permissions for tagging and merging into `main`.

### What this page cannot check

The repository confirms the local manifests, workflow gating and command behavior below. Check four live facts at release time and record each result:

- Live Linux and macOS CI on the merged preparation commit.
- Approval state of the release preparation PR.
- Whether the target tag or GitHub release already exists.
- Live write access to the npm registry.

## Prepare and validate the candidate

1. Open and merge the release preparation PR into `agent-main`. Confirm every version file below matches the release version and [CHANGELOG.md](CHANGELOG.md) contains a non-empty `## X.Y.Z - YYYY-MM-DD` section:
   - `Cargo.toml`
   - all three Formation entries in `Cargo.lock`: `formation`, `formation-core` and `formation-store`
   - `plugin/.claude-plugin/plugin.json`
   - `plugin/.codex-plugin/plugin.json`
   - `plugin/plugin.json`
   - `npm/package.json`
2. Confirm hosted CI is green on Linux and macOS for the merged preparation commit on `origin/agent-main`.
3. Check out that exact merged commit cleanly (`git status --short` prints nothing; `git rev-parse HEAD` matches the merged PR commit).
4. Run the full strict gate and check that it exits 0:

   ```sh
   CI=true STANDARDS_STRICT=1 make ci
   ```

5. Build the release binary and run isolated smoke checks (`--version`, `--help`, roster and mail) under a temporary `FORMATION_HOME`:

   ```sh
   cargo build --locked --release --bin formation
   ```

6. Verify the plugin manifests and terminal output contracts in [terminal output](docs/design/terminal-output/4_decisions.md) (80-column table, stderr behavior, approved fixed-column exceptions, omission notices and complete JSON values). Record any live host check not run.
7. Review [CHANGELOG.md](CHANGELOG.md) and compatibility notes with the operator before tagging.

## Tag and publish the GitHub release

Work from the same clean checkout of the merged preparation commit. **Never move an existing tag, overwrite a published asset or republish an existing release.**

8. Capture the merged preparation PR commit, confirm it is on `origin/agent-main`, create an annotated tag and push it:

   ```sh
   release=$(gh pr view "<PR number>" --json state,mergeCommit --jq 'select(.state == "MERGED") | .mergeCommit.oid') &&
   test -n "$release" &&
   git fetch origin &&
   git merge-base --is-ancestor "$release" origin/agent-main &&
   git tag -a vX.Y.Z "$release" -m 'Formation vX.Y.Z' &&
   git push origin vX.Y.Z
   ```

9. Wait for [release binaries](.github/workflows/release.yml) to turn green on the tag push. The workflow enforces every gate before making the release visible:
   - `build` compiles all four native targets (`aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu`), verifies that `formation --version` matches the tag, writes `.sha256` sidecars and runs `scripts/test-install.sh` offline on every target.
   - `publish` runs only on an authorized `v*` tag push in `constellation-works/formation` after all four builds succeed. Pull requests, branch pushes (including `main`) and manual `workflow_dispatch` runs never publish.
   - `scripts/publish-release.sh` verifies all nine assets (`install.sh`, four binaries and four `.sha256` files), extracts `## X.Y.Z` from [CHANGELOG.md](CHANGELOG.md), stages and verifies all nine uploaded assets, then automatically publishes the GitHub Release (no manual draft step).
   - `smoke-published` installs `vX.Y.Z` anonymously via `install.sh` on macOS and Ubuntu and verifies `formation --version`.
10. **Retry safety:** If a tag workflow is re-run after the public release exists, `scripts/publish-release.sh` makes no writes. It verifies all nine published assets against the candidate digests and exits 0 if identical, or exits non-zero refusing to overwrite on any mismatch. Fix defects forward in a new patch release.

No Homebrew workflow or artifact exists in this checkout. Homebrew distribution remains deferred.

## Publish to npm

The package `@orbit-tools/formation` is a proxy carrying no binary. Its postinstall downloads `formation-<target>` and `formation-<target>.sha256` from the public GitHub Release for `v<version>`, verifies the SHA-256 digest and aborts on any mismatch, missing asset or unsupported platform.

npm publication is a manual operator action. No CI job publishes to npm.

11. Confirm the GitHub Release for `vX.Y.Z` is public (not draft) with all nine verified assets. **npm must never be ahead of its public GitHub Release.**
12. From a clean checkout of the tagged commit, run the offline npm pre-publish checks and verify each passes:

    ```sh
    npm test --prefix npm
    scripts/smoke-npm-install.sh --local-package-check
    cargo build --locked --release --bin formation
    scripts/smoke-npm-install.sh --local-binary-check target/release/formation
    (cd npm && npm publish --dry-run)
    ```

13. **Live write:** Publish from `npm/` as an authorized `@orbit-tools` publisher and complete any 2FA challenge:

    ```sh
    (cd npm && npm publish)
    ```

14. In GitHub Actions, run **smoke npm install** (`workflow_dispatch`) with `version` set to `X.Y.Z`. Confirm all four platform jobs (macOS and Linux, arm64 and x86_64) pass. If the smoke is red, deprecate the broken version with `npm deprecate` and fix forward in a new patch release.

## Promote to main

After the release workflow is green, promote the exact tagged commit to `main` via a pull request merged with a merge commit. Never promote the moving `agent-main` tip and never push directly to `main`.

15. Run the pre-promotion gate against `origin` and push the exact tagged commit to `promote/vX.Y.Z`:

    ```sh
    git fetch origin &&
    tag=vX.Y.Z &&
    scripts/check-promotion.sh pre "$tag" &&
    release=$(git rev-parse --verify "refs/tags/${tag}^{commit}") &&
    git push origin "${release}:refs/heads/promote/${tag}"
    ```

    The gate checks that the tag is an ancestor of `origin/agent-main`, that merging `origin/main` with the tag has zero conflicts, and that the resulting merge tree equals the tagged tree byte for byte. If it fails, stop: inspect any conflict or unreconciled change on `origin/main` before pushing.

16. Open the promotion PR and have an operator merge it using **Create a merge commit** (never squash or rebase, which drop the tagged commit as second parent):

    ```sh
    gh pr create --base main --head "promote/${tag}" \
      --title "Promote ${tag} to main" \
      --body "Promote verified release tag ${tag} to main via merge commit."
    ```

17. Immediately after the PR merges, verify `origin/main` in the same session:

    ```sh
    git fetch origin &&
    scripts/check-promotion.sh post "$tag"
    ```

    This confirms that `origin/main^2` is the exact tagged commit, that it is an ancestor of `origin/agent-main`, and that `origin/main`'s tree matches the tag with zero diff.

### Promoting the first release after a hotfix

When a prior hotfix landed on `main`, `git merge-tree` can conflict on version files, `Cargo.lock` or `CHANGELOG.md` even after back-porting the hotfix to `agent-main`. Confirm with `git merge-tree --write-tree --name-only origin/main "$release"` and `git diff --no-renames --name-only "$release" "$tree"` that only version files, lockfiles and `CHANGELOG.md` differ and the tag already includes the hotfix notes. Build `promote/${tag}` from the tag using `git merge -s ours origin/main`, confirm `git diff --quiet "$release" HEAD`, open the merge-commit PR, and verify afterwards with `scripts/check-promotion.sh post "$tag" --after-hotfix` (checking `origin/main^2^1`). Stop and back-port first if any other file differs.

## Install

This part is for someone installing a release, not for the operator publishing it.

### From a checkout, with the plugins

1. Clone the repository and check out the release tag, such as `vX.Y.Z`.
2. Have Rust 1.89 or newer, Git, Make, jq, Codex and Claude Code available.
3. Run `make update-plugins`. It builds the locked release CLI and installs the Claude and Codex plugins (and Antigravity when `agy` is on `PATH`).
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
