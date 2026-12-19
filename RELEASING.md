---
type: guide
summary: Operator procedure for validating, publishing and promoting a Formation release from a reviewed commit.
reader: The Formation release operator
question: How do I sign, publish and promote a reviewed release?
created_date: 2026-11-29
updated_date: 2026-12-17
last_validated: 2026-12-17
---

# Releasing Formation

To ship a Formation release, land a preparation pull request on `agent-main`, push a version tag on its merged commit so CI verifies and automatically publishes the GitHub Release, publish the npm package, then promote the exact tagged commit to `main` through a merge-commit pull request.

Publication and promotion are separate operations. Each step below names one action and what to check before moving on.

## Contents

- [Branches](#branches)
- [Before you start](#before-you-start)
- [Release signing keys](#release-signing-keys)
- [Prepare and validate the candidate](#prepare-and-validate-the-candidate)
- [Security coverage check](#security-coverage-check)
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
- Confirm that the Actions signing secret is set and matches the public key at the candidate commit.
- Complete the pre-tag [security coverage check](#security-coverage-check) from the last verified security baseline to the exact merged candidate commit, and record the result in the private release owner task.

### What this page cannot check

The repository confirms the local manifests, workflow gating and command behavior below. Check five live facts at release time and record each result:

- Live Linux and macOS CI on the merged preparation commit, through `scripts/verify-release-ci.sh` (step 2).
- Continuous security review coverage from the last verified baseline to the exact merged candidate commit, recorded in the private release owner task (step 7 and [Security coverage check](#security-coverage-check)).
- Approval state of the release preparation PR.
- Whether the target tag or GitHub release already exists.
- Live write access to the npm registry.

## Release signing keys

The release workflow signs `formation-checksums.txt` with RSA PKCS#1 v1.5 and SHA-256. It verifies the detached signature against [release-signing.pub](release-signing.pub) before publishing. The current key is `formation-release-key-2` (RSA 3072-bit), from release 0.6.0. The SHA-256 fingerprint of the DER public key is `5dcd1704b271140cff6995995bac8cb2753e5d512f1b60bf94c3c609ce1e80c7`. Releases up to 0.5.0 were signed with `formation-release-key-1` (`ae30be8ba059e1c2975d8a2de5439c0e41850a0022193656060137bea084bd06`).

### Set up the key and secret

1. The operator generates a dedicated Formation key pair offline and keeps the private PEM in protected custody. Run these commands in a private directory outside the checkout.

   ```sh
   umask 077
   openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:3072 -out formation-release-key.pem
   openssl pkey -in formation-release-key.pem -pubout -out release-signing.pub
   ```

2. The operator sets `FORMATION_RELEASE_SIGNING_KEY_PEM` in the `release` environment of `constellation-works/formation`, never as a repository secret. That environment admits only `v*` tags and needs the operator's approval, and only the `publish` job runs in it. Keep the private PEM out of the checkout, task artifacts and logs.

   ```sh
   gh secret set FORMATION_RELEASE_SIGNING_KEY_PEM --repo constellation-works/formation --env release < formation-release-key.pem
   ```

3. Commit only [release-signing.pub](release-signing.pub). Pin the same public PEM in [install.sh](install.sh) and [the npm installer](npm/scripts/install-binary.js). The CLI embeds the root PEM at build time. Give the public key to the constellation CLI maintainers for their trust set and check the fingerprint before release.

   ```sh
   openssl pkey -pubin -in release-signing.pub -outform DER | openssl dgst -sha256
   ```

### Rotate the key

1. The operator generates a dedicated successor pair, assigns the next key ID and verifies the public fingerprint. Update the root PEM, both installer pins, this runbook and the constellation CLI trust set. Run the development gates and land the trust changes before tagging.
2. The operator replaces `FORMATION_RELEASE_SIGNING_KEY_PEM` in the `release` environment with the successor private PEM, then cuts a new release. Check that signing, verification and the published installer smoke jobs pass. Previously published tags keep their original signatures and assets.
3. Existing Formation binaries pin one key. Announce the new fingerprint and direct users of the old key to install the new release with the installer from the reviewed successor-key checkout or through the newly published npm package. A constellation CLI build must already trust the successor before it can install the rotated release. If the old key is compromised, replace the secret and announce the required upgrade promptly. Previously shipped verifiers keep trusting their embedded key until upgraded.

## Prepare and validate the candidate

1. Open and merge the release preparation PR into `agent-main`. Confirm every version file below matches the release version and [CHANGELOG.md](CHANGELOG.md) contains a non-empty `## X.Y.Z - YYYY-MM-DD` section:
   - `Cargo.toml`
   - all three Formation entries in `Cargo.lock`: `formation`, `formation-core` and `formation-store`
   - `plugin/.claude-plugin/plugin.json`
   - `plugin/.codex-plugin/plugin.json`
   - `plugin/plugin.json`
   - `npm/package.json`
2. Confirm hosted CI is green on Linux and macOS for the merged preparation commit on `origin/agent-main`. Take the full commit ID from the merged PR and run the verifier. It accepts only a completed push or manual run whose head SHA is that commit and whose Linux and macOS jobs both succeeded:

   ```sh
   release=$(gh pr view "<PR number>" --json state,mergeCommit --jq 'select(.state == "MERGED") | .mergeCommit.oid') &&
   test -n "$release" &&
   scripts/verify-release-ci.sh "$release"
   ```

   If it exits 0, go to step 3. A green macOS job on a later `agent-main` head does not count. Branch pushes share one macOS queue, so a newer push can replace the preparation commit's pending macOS job while an earlier one runs. When the verifier fails, wait for any run still in progress on the commit, then rerun it. If a job was cancelled or never started and the branch has moved, run CI on the exact commit through a temporary branch. A manual run has its own queue, so a push cannot supersede it, and it never tags or publishes:

   ```sh
   ci_branch="ci/release-vX.Y.Z" &&
   git fetch origin &&
   git merge-base --is-ancestor "$release" origin/agent-main &&
   git push origin "${release}:refs/heads/${ci_branch}" &&
   gh workflow run ci.yml --ref "$ci_branch"
   ```

   When that run finishes, rerun `scripts/verify-release-ci.sh "$release"`; it checks the run's head SHA and both jobs. If the run started on some other commit, because someone pushed to `ci_branch` first, the verifier rejects it: delete the branch and start again. Delete the temporary branch afterwards, then continue. Do not tag before the verifier exits 0, and never substitute a newer SHA for the preparation commit.

   ```sh
   git push origin --delete "$ci_branch"
   ```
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
7. Complete the [security coverage check](#security-coverage-check) on the exact merged candidate commit `$release` and record the verdict in the private release owner task. Do not hand the commit to the operator for tagging until coverage is complete and no release-blocking finding remains.
8. Review [CHANGELOG.md](CHANGELOG.md) and compatibility notes with the operator before tagging.

## Security coverage check

Run this pre-tag check manually and record the result in the private release owner task until workspace release-readiness automation verifies the same evidence contract automatically. Never place undisclosed findings or private advisory details in pull requests, public CI logs, changelogs or release notes.

1. **Verify the baseline and exact candidate.** Identify `$base` (the last commit with verified security coverage) and `$release` (the exact 40-character merged preparation commit to be tagged), confirm ancestry and list every commit in the range:

   ```sh
   git merge-base --is-ancestor "$base" "$release" &&
   git rev-list --reverse "$base..$release"
   ```

   If no verified baseline exists, or if `git merge-base --is-ancestor "$base" "$release"` fails because the baseline is missing or unrelated, review the full candidate before establishing a new baseline. A targeted retrospective of published advisories is not a full security clearance and does not establish a baseline.

2. **Account for every commit, including manual changes and shipped scripts.** Account for every commit in `git rev-list --reverse "$base..$release"`, including manual merges, security-fork merges (`Merge commit from fork`) and commits without task IDs. Include shipped scripts, workflows, installers and provider procedures (`install.sh`, `npm/`, `scripts/`, `.github/workflows/` and `plugin/`). Record the reason for each low-risk classification. Route changes that touch security boundaries for review as they land rather than waiting for a weekly review slot.

3. **Record boundary evidence and regression guards.** For each affected security boundary, record the expected behavior, reviewer, supporting test or source evidence and remaining gaps (with owner and next action). Cover each applicable boundary:
   - **Room and role authority:** who can replace rosters, load house catalogs, revoke grants, close rooms or carry requests across rooms.
   - **Credentials in code and shipped procedures:** where tokens or secrets can appear in process arguments, environment, logs or shipped skill snippets.
   - **Installer and updater provenance:** when installers and `formation update` authenticate release manifests and binaries before running or replacing code.
   - **Command and untrusted input rendering:** how generated commands, diagnostics or terminal output quote or neutralize untrusted input.
   - **Generated context trust:** whether generated or derived content can acquire instruction authority.

   For any confirmed finding previously missed by review, verify that the missed guarantee is on the review checklist and record the surviving regression test and how it was verified; assign and track a follow-up task for any coverage gap. Keep independent Daybreak scan results alongside this record as a separate signal; neither replaces the other.

4. **Decide clearance and reopen when the head advances.** A review with zero findings passes when coverage across `"$base..$release"` is complete and no release-blocking gap remains. Withhold clearance if `$base` is missing or unverified without a full review, any commit in `"$base..$release"` is unaccounted for, required boundary evidence is missing, a prior coverage verdict is stale or any release-blocking finding remains open.

   Clearance binds strictly to `$release`. If the candidate moves to a newer commit `$new_release` (`test "$new_release" != "$release"`), the prior verdict is invalidated and this check reopens:

   ```sh
   git merge-base --is-ancestor "$release" "$new_release" &&
   git rev-list --reverse "$release..$new_release"
   ```

   Review every additional commit (or the full range from `$base` if `$release` is not an ancestor of `$new_release`), update the private owner task evidence for `$new_release` and re-verify before handing the new commit to the operator for tagging.

## Tag and publish the GitHub release

Work from the same clean checkout of the merged preparation commit. **Never move an existing tag, overwrite a published asset or republish an existing release.**

9. Capture the merged preparation PR commit, confirm it is on `origin/agent-main`, create an annotated tag and push it:

   ```sh
   release=$(gh pr view "<PR number>" --json state,mergeCommit --jq 'select(.state == "MERGED") | .mergeCommit.oid') &&
   test -n "$release" &&
   git fetch origin &&
   git merge-base --is-ancestor "$release" origin/agent-main &&
   git tag -a vX.Y.Z "$release" -m 'Formation vX.Y.Z' &&
   git push origin vX.Y.Z
   ```

10. Wait for [release binaries](.github/workflows/release.yml) to turn green on the tag push. The workflow runs in two phases.

    Pre-publication validation runs before the step that makes the release visible:
    - `build` compiles all four native targets (`aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu`), verifies that `formation --version` matches the tag, writes `.sha256` sidecars and runs `scripts/test-install.sh` offline on every target.
    - `publish` runs only on an authorized `v*` tag push in `constellation-works/formation` after all four builds succeed, and waits in the `release` environment until the operator approves the deployment in the run. Pull requests, branch pushes (including `main`) and manual `workflow_dispatch` runs never publish.
    - `scripts/publish-release.sh --sign` checks the four binaries against their sidecars. It signs the exact tag in the first line (`# release vX.Y.Z`) together with the following `sha256sum` rows for `install.sh`, the four binaries and the four sidecars and verifies the detached signature with the committed public key.
    - The publish step verifies the signature and checks the manifest against those nine files before calling GitHub. It extracts the version notes from [CHANGELOG.md](CHANGELOG.md), stages all eleven assets, checks that they are attached and makes the GitHub Release public.

    Post-publication validation runs after the release is already public, so it cannot keep the release from becoming visible:
    - `smoke-published` (`needs: publish`) installs `vX.Y.Z` anonymously via `install.sh` on macOS and Ubuntu and verifies `formation --version`. If it fails, the release stays public: fix the defect forward in a new patch release (step 11), and never move the tag or overwrite the published release.

    Do not move on to step 12 until every job in the release workflow, including `smoke-published`, is green.
11. **Retry safety:** If a tag workflow is re-run after the public release exists, `scripts/publish-release.sh` makes no writes. It compares all eleven published assets with the verified candidate and exits 0 if identical. Any mismatch stops the retry. Fix defects forward in a new patch release.

No Homebrew workflow or artifact exists in this checkout. Homebrew distribution remains deferred.

## Publish to npm

The package `@orbit-tools/formation` downloads its platform binary from the public GitHub Release for `v<version>`. Its postinstall verifies the manifest signature with the pinned key and compares the binary with the signed SHA-256 before installing it. Sidecars remain available for older package versions.

npm publication is a manual operator action. No CI job publishes to npm.

12. Confirm the GitHub Release for `vX.Y.Z` is public with all eleven verified assets. **npm must never be ahead of its public GitHub Release.**
13. From a clean checkout of the tagged commit, run the offline npm pre-publish checks and verify each passes:

    ```sh
    npm test --prefix npm
    scripts/smoke-npm-install.sh --local-package-check
    cargo build --locked --release --bin formation
    scripts/smoke-npm-install.sh --local-binary-check target/release/formation
    (cd npm && npm publish --dry-run)
    ```

14. **Live write:** Publish from `npm/` as an authorized `@orbit-tools` publisher and complete any 2FA challenge:

    ```sh
    (cd npm && npm publish)
    ```

15. In GitHub Actions, run **smoke npm install** (`workflow_dispatch`) with `version` set to `X.Y.Z`. Confirm all four platform jobs (macOS and Linux, arm64 and x86_64) pass. If the smoke is red, deprecate the broken version with `npm deprecate` and fix forward in a new patch release.

## Promote to main

After the release workflow is green, promote the exact tagged commit to `main` via a pull request merged with a merge commit. Never promote the moving `agent-main` tip and never push directly to `main`.

16. Run the pre-promotion gate against `origin` and push the exact tagged commit to `promote/vX.Y.Z`:

    ```sh
    git fetch origin &&
    tag=vX.Y.Z &&
    scripts/check-promotion.sh pre "$tag" &&
    release=$(git rev-parse --verify "refs/tags/${tag}^{commit}") &&
    git push origin "${release}:refs/heads/promote/${tag}"
    ```

    The gate checks that the tag is an ancestor of `origin/agent-main`, that merging `origin/main` with the tag has zero conflicts, and that the resulting merge tree equals the tagged tree byte for byte. If it fails, stop: inspect any conflict or unreconciled change on `origin/main` before pushing.

17. Open the promotion PR and have an operator merge it using **Create a merge commit** (never squash or rebase, which drop the tagged commit as second parent):

    ```sh
    gh pr create --base main --head "promote/${tag}" \
      --title "Promote ${tag} to main" \
      --body "Promote verified release tag ${tag} to main via merge commit."
    ```

18. Immediately after the PR merges, verify `origin/main` in the same session:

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

The standalone installer, npm installer, updater and generated recovery command share the signed manifest. Verify that the first line names the exact release once. Manifests through v0.5.0 lack this binding. New clients refuse those manifests. Older clients cannot enforce the new check.

For recovery, obtain the current `install.sh` from an independently verified checkout. Run it with a version-bound tag and a fresh `FORMATION_INSTALL_DIR`. Check the staged binary with `--version` before switching paths. Keep the existing installation until verification succeeds. The installer uses `openssl` to verify the checksum manifest signature with the embedded key, then checks the version-pinned binary against its signed SHA-256.

```sh
sh install.sh vX.Y.Z
```

It installs to `$HOME/.local/bin`. Set `FORMATION_INSTALL_DIR` to choose another destination.

### The CLI only, from a checkout

Run `make install` from the tagged checkout. It builds the locked release binary and copies it to `~/.cargo/bin`. Set `INSTALL_BIN_DIR` to choose another destination.
