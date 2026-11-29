---
type: guide
summary: Operator procedure for validating and publishing a Formation release from a reviewed commit.
created_date: 2026-11-29
updated_date: 2026-11-29
---

# Releasing Formation

Publication is an operator action. Preparation does not create a tag or a
GitHub release. The first candidate is `v0.1.0`; confirm the final reviewed
commit on `agent-main` and its CI before tagging. The preparation base was
`3a2fe8984d32c1bb1822e68e7eeb7c6b7860d785`; the release documentation itself
must also be merged and the resulting commit validated before it is the tag
candidate. Do not tag the preparation base as if it included these notes.

## Validate the candidate

1. Fetch `agent-main`, check out the exact reviewed commit, and check
   `git status --short` is empty and `git rev-parse HEAD` matches the approved
   SHA. Confirm hosted Linux and macOS CI for that SHA.
2. Check `Cargo.toml`, all three Formation entries in `Cargo.lock`,
   `plugin/.claude-plugin/plugin.json`, `plugin/.codex-plugin/plugin.json`,
   and `plugin/plugin.json` agree with the proposed version. Resolve any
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

The tag push runs the [release workflow](.github/workflows/release.yml). Wait for all four native builds and installer smoke tests: `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, and `x86_64-unknown-linux-gnu`. The workflow creates a GitHub draft with `install.sh`, one `formation-<target>` binary and one matching `.sha256` per target. Confirm the tag resolves to the approved SHA, check all eight binary and checksum assets and verify each SHA-256 against its downloaded binary. Review the draft and replace its generated notes with the candidate section of [CHANGELOG.md](CHANGELOG.md), removing “candidate”. Publish the draft only after review. Do not move an existing tag; resolve a collision with Daniel. npm and Homebrew distribution are deferred.

## Install

Clone the repository and check out the release tag. With Rust 1.89 or newer,
Git, Make, jq, Codex and Claude Code available, run `make update-plugins`.
It builds the locked release CLI, installs the Claude and Codex plugins, and
installs Antigravity when `agy` is available. Keep the checkout in place and
open new client chats to load hooks. For CLI-only use, download `install.sh` from the release and run `sh install.sh v0.1.0`; it downloads the version-pinned platform binary and verifies its SHA-256. Set `FORMATION_INSTALL_DIR` to select the destination. Alternatively run `make install` from the tagged checkout.
See [usage](docs/usage.md#plugin-package) for provider requirements and limits.
