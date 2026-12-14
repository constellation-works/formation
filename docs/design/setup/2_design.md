---
title: Formation — Setup design
owner: claude
created_date: 2026-12-05
updated_date: 2026-12-13
last_validated: 2026-12-13
status: Draft
feature: setup
doc_role: design
type: design
summary: How `formation init` selects providers, places the skill and hooks, owns what it wrote and coexists with the plugins.
tags: [setup]
paths: ["crates/formation/src/command/init.rs", "crates/formation-core/src/app/init/**", "crates/formation-store/src/repository/scaffold.rs"]
related_features: [shift-messaging]
related_artifacts: []
---

# Formation — Setup design

This covers `formation init` and `formation update` as built.

## Contents

- [1. Payload](#1-payload)
- [2. Providers and targets](#2-providers-and-targets)
- [3. Ownership](#3-ownership)
- [4. Coexisting with the plugins](#4-coexisting-with-the-plugins)
- [5. Update](#5-update)
- [6. Concerns & Honest Limitations](#6-concerns--honest-limitations)

## 1. Payload

The CLI handler embeds `plugin/skills/formation/**`, `plugin/hooks/claude.json`, `plugin/hooks/codex.json`, `plugin/hooks.json` and `plugin/plugin.json` with `include_bytes!`. The skill list is written out in the handler with `SKILL.md` last, so the entry point is published after every file it links to. The integration test compares the installed skill with the plugin directory file for file, so a file added to the plugin and not to the list fails CI.

## 2. Providers and targets

Without `--provider`, `init` installs for each provider whose directory exists (`~/.claude`, `~/.codex`, `~/.gemini`). Only a missing directory is absent. A directory that exists but is refused (writable by group or other users, see [4_decisions.md](4_decisions.md)) is held back: it is reported as `skipped` with the refusal beside the providers that install, and when none can install the command fails with the refusal (`init_conflict`). The same holds for a refused target file (a provider's hook document, a skill or extra file, or a file an earlier `init` would retire): every target is inspected before any file is written, so a refused provider writes nothing and the others still install; when none can install the command fails naming every distinct refused path and writes nothing. Refusals for one provider are joined into that provider's report (so two refused files of one provider name both paths), distinct from refusals across providers, which are joined the same way when no provider can install. Any file written before a later error is recorded in the receipt before the error returns, so a rerun after fixing the cause updates rather than preserves it. That holds only when the receipt itself saves. If the save also fails (a full volume, a read-only Formation home), the error keeps the provider's code and message and adds the receipt path and why it was not saved; the files written earlier are then unrecorded, so a rerun preserves them as unowned until they are removed, and the message says so. With no directory found it refuses with `no_provider`. Targets are user scope, matching the plugins:

| Provider | Skill | Hooks |
| --- | --- | --- |
| Claude Code | `$CLAUDE_CONFIG_DIR` or `~/.claude`, `skills/formation/` | groups merged into `settings.json` |
| Codex | `~/.agents/skills/formation/` | groups merged into `$CODEX_HOME/hooks.json` |
| Antigravity | `~/.gemini/config/plugins/formation/skills/formation/` | `hooks.json` and `plugin.json` written whole, the layout `agy plugin install` leaves |

Scripts under `scripts/` are written `0755`, other skill files `0644`, a new hook configuration `0600`; a rewritten file keeps its mode. New directories are `0700`.

## 3. Ownership

`init` takes `init.lock` in the Formation home, reads `init.json`, and for each file:

- missing: written, `created`;
- identical to the payload: `unchanged`; if the file is already owned and is a script missing its execute bits, it is re-moded and reported `updated`. A matching unowned file, including a script missing its execute bits, is left untouched and is not recorded in `init.json`;
- matching the receipt digest: rewritten, `updated`;
- anything else, a link or a non-file: `preserved`, with the reason.

A file in the receipt that the payload no longer ships is removed when unedited (`removed`) and its directory with it when empty; otherwise `preserved`. Digests are 64-bit FNV-1a: they detect edits, not tampering.

Hook documents are merged as JSON. Per event, Formation's previous groups are replaced in place by the payload's; groups already present are left in place, and matching groups not already recorded in `init.json` remain unowned. If the user removed or changed a previous group, the event is preserved and the file reported `preserved` with the events named. Every other key, event and group is kept. No trust state is written: Codex asks for review and trust of new or changed hooks, and the report's `next` steps say so.

The Formation home gets `rooms/` and `sessions/` when missing. Existing rooms and seats are not read or changed.

## 4. Coexisting with the plugins

`make update-plugins` stays the checkout route. To keep one source of hooks per provider, `init` skips:

- Claude Code when `plugins/installed_plugins.json` lists a `formation@…` plugin;
- Codex when `config.toml` has a `[plugins."formation@…"]` table;
- Antigravity when `~/.gemini/config/plugins/formation` exists and the receipt has no Antigravity entry (an `agy plugin install` copy).

The skip names the uninstall command that hands the provider to `init`. `init` never writes the Claude and Codex registries, so `peek` reads them whatever their mode: a group- or other-writable one is read rather than refused. `peek` keeps the 4 MiB cap, so a larger regular file is refused. A link or non-regular entry is not read, and a registry that lists no `formation@…` plugin, or whose Claude JSON does not parse, leaves its provider installable.

The Antigravity plugin directory is read only as an existence marker: any entry at that path, a link included, skips Antigravity while the receipt has no Antigravity entry. Once `init` owns Antigravity, the same directory is the skill and hook write destination (§2), and a group- or other-writable one is refused.

## 5. Update

`formation update` is a core app ([app/update](../../../crates/formation-core/src/app/update/mod.rs)) that decides, and a CLI host port ([command/update.rs](../../../crates/formation/src/command/update.rs)) that runs each step as a supervised child through `command/common/probe.rs` (its own process group, a deadline, TERM then KILL, bounded output) with a cleared environment and an allowlist: `curl` for the release redirect and downloads, `openssl` for signature verification, `npm`, and the new binary's `init`. Every child has a fixed argument vector; no shell runs. The core computes binary SHA-256 in process with `sha2`. Before parsing a checksum, it asks the host to verify `formation-checksums.txt.sig` over the original `formation-checksums.txt` bytes with the public PEM embedded from the repository root. The host gives OpenSSL private temporary files and removes them after the probe. Each metadata response is limited to 16 KiB by curl, with a separate bounded child output limit.

1. **Target.** `--version` names it; otherwise `releases/latest` resolves once to an exact tag, and every later step uses that tag. Resolving it needs `curl`: without `curl` and without `--version`, the run is refused with `update_curl` before the owner is checked. A running build newer than it stays (`latest.max(current)`). `curl` runs with `--proto =https`, a connect timeout and a minimum transfer speed, so a stalled transfer ends.
2. **Owner.** An executable whose canonical path runs through `node_modules/@orbit-tools/formation` belongs to npm. If npm is not on `PATH`, `update` reports the install command without changing anything. Otherwise, before installing, it runs `npm root -g` and verifies that the package under that root contains this binary at `binaries/formation`. If that npm prefix does not own the binary (for example, nvm, pnpm or an npx cache selected a different prefix), it refuses before `npm install -g`, reports that nothing was installed, gives the command to run with the npm that owns the binary, and skips converge. For a matching package, it verifies the target's checksum signature and platform entry before running `npm install -g @orbit-tools/formation@<target>`. The package verifies the signature and binary digest in postinstall and on a deferred install. After the install, it reads the version from the package at the same canonical path qualified before installation and confirms that it is the target version; a changed path, unreadable manifest or version mismatch is reported with the command. A standalone executable is release-owned if its SHA-256 matches its version's signed checksum. If the signed digest is absent or differs, the binary is `unrecognized` and the report prints a recovery command that also checks the pinned signature before installing. Without `curl`, an exact-version standalone run reports `unchecked` with that command. An HTTP failure other than 404 aborts the fetch. Missing or invalid signatures for a fetched manifest yield `update_signature`.

   After the package reaches the target version, the wrapper must materialize a binary reporting that version before skill and recorded hook convergence begins. A wrapper failure or version mismatch returns `update_npm_verify` with a nonzero exit: the package was installed, binary verification failed, and convergence remains pending. Repair using the reported npm install command, verify `formation --version`, then rerun `formation update --version <target>` with the reported target.
3. **Replace.** After verifying the target's signed platform checksum, the `formation-<target>` asset downloads into a staging file created exclusively (`O_EXCL`, `0600`) in the executable's own directory, so the final rename stays on one filesystem and `curl` never writes through a planted link. `curl --max-filesize` matches the 256 MiB read cap. The digest must be 64 hex digits and match before the staged file is made `0755`. The store acquires the advisory lock beside that executable (for example, `.formation.update.lock`) and compares the destination's file identity and modification metadata with what supplied the verified ownership bytes. The bounded lock covers the comparison and rename, so a second update cannot commit from the same stale destination. A competing destination change yields `update_conflict` before publication. On error, `update` attempts to remove any staging file still present. An error before rename means this attempt did not publish a replacement. On `update_conflict`, the destination is left as found, which may be a competing update’s replacement or no file. After rename, the parent directory is synced; if that sync fails, `update` reports an error although the new binary may already be visible, and its persistence across a crash is unconfirmed. The lock file remains for the next update.
4. **Converge.** The new binary runs `init --provider …`. It runs only an executable named `formation`, so a test harness binary is refused; tests publish a stand-in script as the fixture release for the providers in the receipt. No receipt means no converge, and a step to run `formation init`. A failure here (an older release without `init`) is reported in `next`; the binary stays installed.

`--check` establishes the owner when the target differs from the running version: a release-owned binary verifies the target checksum signature and platform digest before reporting `would_replace`. A same-version standalone check reports `current` with owner `unchecked` and makes no checksum request. The release workflow publishes that checksum with the platform asset. If it is absent, the check reports `target_unverified` and says availability is unverified; it does not claim the target would be replaced. The check downloads only release metadata and leaves the install directory and Formation state untouched, so it works in a read-only install directory. A rerun at the target version skips the binary and runs the converge again, so it finishes a partial run.

## 6. Concerns & Honest Limitations

- **Key order.** Merging rewrites `settings.json` or `hooks.json` through `serde_json`, which sorts object keys. Values are preserved; the key order of a file `init` changes is not. An unchanged file is not rewritten.
- **Plugin installed after `init`.** Installing the plugin after `init` leaves both copies of the hooks; `init` skips the provider from then on but does not remove its earlier groups.
- **Codex skill path.** `~/.agents/skills` is where Orbit links skills for Codex discovery; Codex reads it on this host. Other Codex builds were not checked.
- **Antigravity loading.** That Antigravity loads a plugin directory written without `agy plugin install` is unverified; live hook firing there is unverified in any case ([Antigravity guide](../../../plugin/skills/formation/references/provider-antigravity.md)).
- **Checkout builds.** A binary from `make install` does not match any published digest, so `formation update` reports it and leaves it in place; `make install` or the reported verified install command changes it.
- **Other writers.** The advisory lock coordinates release updates. An installer or manual write that ignores the lock can still race the final comparison and rename.
- **Trust anchor.** The updater and installers use an embedded public key to authenticate the manifest. Start a fresh shell install from a trusted copy of the installer, since the script runs before it can verify the binary. [Release signing keys](../../../RELEASING.md#release-signing-keys)
- **Path keys.** Receipt keys are absolute paths, so moving `HOME` or `CODEX_HOME` orphans the old entries; they are kept, not cleaned.
