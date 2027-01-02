---
title: Formation — Setup design
owner: claude
created_date: 2026-12-05
updated_date: 2027-01-02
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

Today hooks find a joined seat by session ID. The unbuilt [standing-groups design](../standing-groups/2_design.md) would keep that lookup when `FORMATION_SHIFT` replaces `FORMATION_GROUP`, so an open chat would need no new variable.

This covers `formation init`, `formation update` and `formation uninstall` as built.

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

For Codex, `~/.agents` itself must be a real directory, not a symbolic link. If `~/.agents` is a symbolic link, `init` and `uninstall` refuse Codex with `init_conflict`: without `--provider`, `init` reports Codex as `skipped` and installs other clients; with `--provider codex`, `init` fails. Replace `~/.agents` with a real directory and rerun `formation init`.

Scripts under `scripts/` are written `0755`, other skill files and Antigravity's `hooks.json` and `plugin.json` `0644`, a new merged hook configuration `0600`. A rewritten merged hook configuration (Claude's `settings.json`, Codex's `hooks.json`) keeps its existing mode; an unedited receipt-owned whole file — a skill file or Antigravity's `hooks.json`/`plugin.json` — is rewritten at the mode above when its bytes change; and an unchanged receipt-owned script is rewritten to `0755` and reported `updated` whenever its existing mode differs from `0755`, including when all execute bits are already present. New directories are `0700`.

## 3. Ownership

`init` takes `init.lock` in the Formation home, reads `init.json`, and for each file:

- missing: written, `created`;
- identical to the payload: `unchanged`; if the file is receipt-owned, its bytes match, and it is a script whose existing mode differs from `0755`, it is rewritten to `0755` and reported `updated`, including when all execute bits are already present. A matching unowned file, including a script at any other mode, is left untouched and is not recorded in `init.json`;
- matching the receipt digest: rewritten, `updated`;
- anything else, a link or a non-file: `preserved`, with the reason.

A file in the receipt that the payload no longer ships is removed when unedited (`removed`) and its directory with it when empty; otherwise `preserved`. Digests are 64-bit FNV-1a: they detect edits, not tampering.

Hook documents are merged as JSON. Per event, Formation's previous groups are replaced in place by the payload's; groups already present are left in place, and matching groups not already recorded in `init.json` remain unowned. If the user removed or changed a previous group, the event is preserved and the file reported `preserved` with the events named. Every other key, event and group is kept. No trust state is written: Codex asks for review and trust of new or changed hooks, and the report's `next` steps say so.

A refresh from an earlier release's recorded groups therefore leaves one Formation group per event, so each event starts one `formation hook` process, and a rewritten merged hook file keeps its existing mode (§2) — a changed receipt-owned whole file instead takes its payload mode, and an unchanged receipt-owned script whose mode differs from `0755` is rewritten to `0755` and reported `updated` (§2); a second run reports everything `unchanged`. Every shipped hook command is `formation hook --provider <client> --event <event>` with no `--group`: the hook reads the session ID from the client's input and finds the session's own binding ([decision](4_decisions.md#hooks-name-no-cli-contract)). `init` records only files and hook groups; it never binds a session or seat, and it installs no provider in place of one it skipped.

`init` creates the Formation home when it is missing. Existing groups and seats are not read or changed. Under `init.lock`, `init` also creates the example `duty.toml` from the binary (the shipped `examples/duty.toml`) only when nothing exists at that path, with a no-replace publish, and reports it `created`. An existing file, edited, invalid, a link or anything else, is never replaced or recorded in `init.json`: it is reported `unchanged` when it equals the example and `preserved` otherwise. `formation update` converges through `init`, so it follows the same rule.

When `init` installs at least one provider, it runs a bounded, non-executing filtered scan of the invoking `PATH` and records `hook_executable` (`status`: `candidate`, `shell_only`, `untrusted_path`, or `missing`; optional `candidate`; `untrusted_preceding`; and `verified: false`). The scan inspects only clean absolute `PATH` entries (`is_absolute`, no `.` or `..` segments) that are not world-writable (`0o002`), and requires the candidate and its canonical parent directory not to be world-writable; it never probes outside `PATH` or executes the candidate. Because shipped hooks use the client launcher's unfiltered lookup, any untrusted `PATH` entry preceding a trusted candidate yields `untrusted_path` (warning fail-closed), a candidate under `$HOME` or a shell-configured package-manager/version-manager directory (`~/.local/bin`, `~/.cargo/bin`, Homebrew, `nvm`, `fnm`, `volta`, `mise`, `asdf`, `nodenv`) yields `shell_only`, and even `candidate` explicitly marks `verified: false` in JSON and notes unverified launcher and desktop `PATH` lookup in human output.

### Removing integrations

`formation uninstall` previews cleanup without creating a home or taking a write lock. With `--confirm` it rereads the receipt under `init.lock`. It checks the current profile's skill and plugin paths, including files from earlier payloads. It retires whole files by receipt digest and merges an empty set of wanted groups into each recorded shared hook document. Each exact group in the receipt accounts for one occurrence. The shared document keeps its mode and unrelated settings. Links and edits stay in place.

Cleanup releases processed entries, including edits, so another run cannot claim them and `update` no longer refreshes a removed provider. Other profiles and hook files it could not parse stay on the receipt. If a later path fails, cleanup saves progress before returning the error. A missing receipt means no work. A malformed one stops cleanup. The command never opens a group, removes duties, runs a package manager or deletes the executable. See [Removing Formation](../../usage.md#removing-formation).

## 4. Coexisting with the plugins

`make update-plugins` stays the checkout route. To keep one source of hooks per provider, `init` skips:

- Claude Code when `plugins/installed_plugins.json` has at least one `formation@…` entry with a non-empty array containing a `"scope": "user"` record, and that ID is not set to boolean `false` under `enabledPlugins` in `settings.json` (empty arrays and `project`/`local`-only records do not qualify);
- Codex when `config.toml` parses as TOML with at least one `[plugins]` table entry for `formation@…` (any valid TOML key quoting or inline table) whose `enabled` key is omitted or boolean `true` (`enabled = false` and invalid non-boolean `enabled` values do not qualify);
- Antigravity when `~/.gemini/config/plugins/formation` exists and the receipt has no Antigravity entry (an `agy plugin install` copy).

Each entry is evaluated on its own: one disabled, invalid or empty entry does not cancel another qualifying entry. These checks classify registry/configuration state and do not inspect plugin payloads or verify that the client loaded the plugin's hooks and skill.

The skip names the uninstall command that hands the provider to `init` only when the registry's plugin ID is `formation@` followed by a marketplace of one or more ASCII letters, digits, `.`, `_` or `-`. For any other entry the skip names the registry file and asks for that entry to be corrected or removed, and prints no uninstall command. Antigravity's skip always names `agy plugin uninstall formation`. `init` never writes the Claude and Codex registries, so `peek` reads them (and Claude's `settings.json` when checking `enabledPlugins`) whatever their mode: a group- or other-writable registry is read rather than refused. `peek` keeps the 4 MiB cap, so a larger regular file is refused. A link or non-regular entry is not read, and a registry that lists no active user-scope `formation@…` plugin, or whose JSON or TOML does not parse, leaves its provider installable (and malformed `settings.json` does not disable a user-scope plugin).

The Antigravity plugin directory is read only as an existence marker: any entry at that path, a link included, skips Antigravity while the receipt has no Antigravity entry. Once `init` owns Antigravity, the same directory is the skill and hook write destination (§2), and a group- or other-writable one is refused.

## 5. Update

`formation update` is a core app ([app/update](../../../crates/formation-core/src/app/update/mod.rs)) that decides, and a CLI host port ([command/update.rs](../../../crates/formation/src/command/update.rs)) that runs each step as a supervised child through `command/common/probe.rs` (its own process group, a deadline, TERM then KILL, bounded output) with a cleared environment and an allowlist: `curl` for the release redirect and downloads, `openssl` for signature verification, and the new binary's `init`. It never runs `npm`, the npm package's wrapper or its installer script. Every child has a fixed argument vector; no shell runs. The core computes binary SHA-256 in process with `sha2`. Before parsing a checksum, it asks the host to verify `formation-checksums.txt.sig` over the original `formation-checksums.txt` bytes with the public PEM embedded from the repository root. The host gives OpenSSL private temporary files and removes them after the probe. Each metadata response is limited to 16 KiB by curl, with a separate bounded child output limit.

1. **Target.** `--version` names it; otherwise `releases/latest` resolves once to an exact tag, and every later step uses that tag. Resolving it needs `curl`: without `curl` and without `--version`, the run is refused with `update_curl` before the owner is checked. A running build newer than it stays (`latest.max(current)`). `curl` runs with `--proto =https`, a connect timeout and a minimum transfer speed, so a stalled transfer ends.
2. **Owner.** The executable is a release install only if its SHA-256 matches its own version's signed checksum: the manifest's signature verifies with the pinned key, and the manifest lists exactly one 64-digit lowercase digest for the platform asset. Otherwise it is `unrecognized` and reported with a recovery command that also checks the pinned signature before installing into the executable's own directory, never replaced. A version with no manifest (an unsigned legacy release) is reported the same way. Without `curl` the check does not run: an exact-version run reports the same command, with the owner `unchecked` (`npm` for an npm install). An HTTP failure other than 404 aborts the fetch. Missing or invalid signatures for a fetched manifest yield `update_signature`, and so does a missing `openssl`. An executable whose canonical path runs through `node_modules/@orbit-tools/formation` is the binary the package's installer fetched from the release (`binaries/formation`); it passes the same check and is reported with owner `npm`. The package registry is not a trust root for `update`: the signed release manifest is, so `update` never runs `npm install`, whose lifecycle scripts, wrapper and installer the registry alone vouches for.
3. **Replace.** The target's signed manifest is verified the same way; when it is not published or lists no entry for the platform, the run fails with `update_resolve`, and a malformed entry or a download that does not match fails with `update_checksum`, each before anything downloaded runs and with the installed binary left in place. For an npm install the replaced file is the package's `binaries/formation`; the package's wrapper, installer script and `package.json` are left as installed. The `formation-<target>` asset downloads into a staging file created exclusively (`O_EXCL`, `0600`) in the executable's own directory, so the final rename stays on one filesystem and `curl` never writes through a planted link. `curl --max-filesize` matches the 256 MiB read cap. The digest must match before the staged file is made `0755`. The store acquires the advisory lock beside that executable (for example, `.formation.update.lock`) and compares the destination's file identity and modification metadata with what supplied the verified ownership bytes. The bounded lock covers the comparison and rename, so a second update cannot commit from the same stale destination. A competing destination change yields `update_conflict` before publication. On error, `update` attempts to remove any staging file still present. An error before rename means this attempt did not publish a replacement. On `update_conflict`, the destination is left as found, which may be a competing update’s replacement or no file. After rename, the parent directory is synced; if that sync fails, `update` reports an error although the new binary may already be visible, and its persistence across a crash is unconfirmed. The lock file remains for the next update.
4. **Converge.** The new binary runs `init --provider …`. It runs only an executable named `formation`, so a test harness binary is refused; tests publish a stand-in script as the fixture release for the providers in the receipt. No receipt means no converge, and a step to run `formation init`. A failure here (an older release without `init`) is reported in `next`; the binary stays installed.

`--check` establishes the owner when the target differs from the running version: a release-owned binary, the binary inside an npm install included, verifies the target checksum signature and platform digest before reporting `would_replace`. A same-version standalone check reports `current` with owner `unchecked` and makes no checksum request. The release workflow publishes that checksum with the platform asset. If it is absent, the check reports `target_unverified` and says availability is unverified; it does not claim the target would be replaced. The check downloads only release metadata and leaves the install directory and Formation state untouched, so it works in a read-only install directory. A rerun at the target version skips the binary and runs the converge again, so it finishes a partial run.

## 6. Concerns & Honest Limitations

- **Desktop GUI `PATH`.** `formation init` runs a non-executing filtered scan of only its own process `PATH`, never a client launcher's unfiltered lookup or a separate desktop app's `launchd` environment. Every `hook_executable` report sets `verified: false`; a `candidate` result indicates only a non-shell-only candidate with no preceding untrusted `PATH` entries in the invoking environment, so delivery still requires verification in a new chat.
- **Key order.** Merging rewrites `settings.json` or `hooks.json` through `serde_json`, which sorts object keys. Values are preserved; the key order of a file `init` changes is not. An unchanged file is not rewritten.
- **Plugin installed after `init`.** Installing the plugin after `init` leaves both copies of the hooks; `init` skips the provider from then on but does not remove its earlier groups.
- **Codex skill path.** `~/.agents/skills` is where Orbit links skills for Codex discovery; Codex reads it on this host. Other Codex builds were not checked. `~/.agents` must be a real directory (not a symbolic link): `0.7.0` accepted a linked `~/.agents` on `init`, so setups that link `~/.agents` from a dotfiles repository must make `~/.agents` a real directory before rerunning `formation init`.
- **Antigravity loading.** That Antigravity loads a plugin directory written without `agy plugin install` is unverified; live hook firing there is unverified in any case ([Antigravity guide](../../../plugin/skills/formation/references/provider-antigravity.md)).
- **Checkout builds.** A binary from `make install` does not match any published digest, so `formation update` reports it and leaves it in place; `make install` or the reported verified install command changes it.
- **Other writers.** The advisory lock coordinates release updates. An installer or manual write that ignores the lock can still race the final comparison and rename.
- **Release identity.** The signed manifest begins with a single `# release vX.Y.Z` line, followed by the checksum rows. The standalone and npm installers, updater and generated recovery command verify the signature and require the exact requested tag before accepting any digest. The updater also requires the running tag when checking ownership. Missing, repeated or mismatched identity stops replacement. Older manifests cannot establish ownership or authorize a target. For recovery, use a trusted copy of the current installer and a release with a signed tag.
- **Release discovery.** Without `--version`, the updater follows an unsigned redirect to select the latest tag. A delivery service can withhold a newer release, so `current` only compares the running version with the reported target. To require a specific release, pass `--version` with a version confirmed independently.
- **Trust anchor.** The updater and installers use an embedded public key to authenticate the manifest. Start a fresh shell install from a trusted copy of the installer, since the script runs before it can verify the binary. [Release signing keys](../../../RELEASING.md#release-signing-keys)
- **npm package files.** An updated npm install keeps the wrapper, installer script and `package.json` of the version npm installed, so `npm ls -g` reports that version. The signed manifest covers the release binaries, not the npm package, so `update` cannot authenticate a newer package's files and does not install them; moving them is an `npm install` the operator runs. A later `npm rebuild` reruns that version's installer, which fetches that version's binary.
- **Path keys.** Receipt keys record physical paths (existing ancestors canonicalized), so moving `HOME` or `CODEX_HOME` orphans old entries; they are kept, not cleaned. `uninstall` accepts a recorded path only when it literally matches the current physical path: entries that match only through a symlink are preserved (run `formation init` on that profile first if it is the intended installation), and legacy relative keys from older releases are preserved for manual removal. Running `formation init` through a changed symlink adopts the pointed-to profile's matching receipt entries as an ordinary upgrade, after which `uninstall` manages that physical profile.
