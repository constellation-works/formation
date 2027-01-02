---
title: Formation — Setup decisions
owner: claude
created_date: 2026-12-05
updated_date: 2027-01-02
last_validated: 2026-12-05
status: Draft
feature: setup
doc_role: decisions
type: design
summary: Why `formation init` works in user scope, skips plugin-managed providers and has its own file adapter, and how `formation update` downloads, verifies and decides what it may replace.
tags: [setup]
paths: ["crates/formation-core/src/app/init/**", "crates/formation-core/src/app/update/**", "crates/formation/src/command/update.rs", "crates/formation-store/src/repository/scaffold.rs"]
related_features: [shift-messaging]
related_artifacts: []
---

# Formation — Setup decisions

Record non-obvious decisions here by title. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule.

## User scope, not a project directory

**Recorded:** 2026-12 · `formation init`
**Code anchors:** `crates/formation-core/src/app/init/provider.rs::layout`

### Context

`scribe init` writes into one project (`--target`). Formation's plugins install in user scope, and a seat joins mail from any workspace.

### Decision

`formation init` writes each provider's user configuration and takes no target directory.

### Consequences

One run serves every workspace on the host. **Cost:** a per-project install would need a new option.

## Skip a provider whose plugin is installed

**Recorded:** 2026-12 · `formation init`
**Code anchors:** `crates/formation-core/src/app/init/provider.rs::plugin_installed`

### Context

The plugin and `init` install the same hooks. Both active means every prompt and Stop delivers mail twice.

### Decision

`init` detects the plugin and skips that provider, naming the uninstall command when the plugin ID is valid. When the ID is not valid, the skip names the registry file to correct instead, with no command ([2_design §4](2_design.md#4-coexisting-with-the-plugins)). `make update-plugins` is unchanged.

### Consequences

A checkout host keeps working as before. **Cost:** detection reads each client's own records (`installed_plugins.json`, `config.toml`), which can change shape between client versions.

## A store file adapter for provider directories

**Recorded:** 2026-12 · `formation init`
**Code anchors:** `crates/formation-store/src/repository/scaffold.rs`

### Context

`clippy.toml` sends every file access through `cw_fs`, which refuses files and directories open to group or other bits and writes only `0600`. Provider configuration is commonly `0644`/`0755`, and the skill's probe scripts must be executable.

### Decision

`repository/scaffold.rs` carries the one module-level exemption from the file entries. Rather than one uniform rule, each function enforces its own checks:

- **Write-bit (`0o022`) refusal.** `inspect` refuses regular files and directories writable by group or other users (`Entry::Other` is returned before the mode check). `ensure_dir` checks `root` and each component below it; a link at `root` is allowed when its resolved target is a directory without those write bits. A dangling link or non-directory root is refused. `read_owned` validates parent directory and file against symlinks, non-directories/non-regular entries, foreign ownership and `0o022` write bits (via `cw_fs`), while allowing operator-owned readable modes such as `0755` and `0644`. `file_len` uses `cw_fs::inspect_file` and `lstat` alone (refusing symlinks, non-regular entries, foreign owners and group/other permission bits). `close_fence_config` resolves `/etc` via `canonical` and checks protected system ancestors and both files for owner and no `0o022` write bits before calling `is_executable` and `read` (refused on non-Unix). `resolve_root` and `resolve_dir` make no `0o022` write-bit check; they only resolve paths, leaving mode checks to callers such as `init`.
- **Reads without a write-bit check.** `peek`, `read` and `read_for_replace` make no `0o022` write-bit check (and no owner check). `peek` detects a provider's plugin registry (`installed_plugins.json`, Codex's `config.toml`) or the presence of the Antigravity plugin directory (and checks artifact source parent directories); `init` never writes the two registries, so `peek` reads them whatever their mode (the mode a provider creates them with is the provider's, and no fixture here establishes it). `peek` still enforces a 4 MiB cap and reports a link or non-regular entry seen at `lstat`. For Antigravity, `init` writes the same directory once it manages the provider, so the unmanaged read covers only detection. `read` and `read_for_replace` enforce the caller's cap and reject a link or non-regular entry seen at `lstat`; `formation update` verifies a signed SHA-256 digest around them, `close_fence_config` checks ownership and `0o022` before calling `read`, and `artifact` hashes the bytes `read` returns without checking `0o022`.
- **Link following and `lstat`-to-open windows.** `canonical`, `is_executable` and `check_trusted_executable_in` follow links. `check_trusted_executable_in` checks only `0o002` (other-writable, never `0o020` so group-writable Homebrew prefixes stay diagnosable) on the `PATH` directory, the resolved executable and its canonical parent directory, distinguishing `Untrusted` from `Absent`, and reads no bytes. `chmod` follows links through `std::fs::set_permissions` (masked to `0o755` on Unix; no-op on non-Unix); `write` publishes through `cw_fs::write_atomic` and then calls the same `set_mode` helper, so its mode change also follows links. `inspect`, `peek` and `read` call `symlink_metadata` (`lstat`) and then `File::open` by path without rechecking file identity, so a swap in that window (requiring write access to the parent directory) is followed; `read_for_replace` (Unix only) and `read_owned` on the shared-mode path recheck file identity across open and read. `create_new`, `create_file`, `durable_replace` and `remove` do not follow a link at the destination (`durable_replace` checks `symlink_metadata` and renames under a lock beside the target). `resolve_root` resolves links in ancestors and `..` traversals but appends the final component unresolved, so a linked configured root stays a link for `init` to refuse; `resolve_dir` resolves a link at the directory itself. Both refuse a non-leading `.` after anything but an existing real directory, checked by `lstat` on the raw segment without following links, so a trailing `.` never dereferences a final symlink root (missing, regular-file and symlink components there are refused).

The alternative was to relax `cw_fs` itself for shared modes, which would weaken privacy checks for rooms, homes and sessions.

### Consequences

The private-data rules stay intact for rooms and sessions. **Cost:** a second file path to review, with per-function rules rather than one blanket guarantee; it is confined to one module. Callers that need ownership, `0o022` refusal or symlink-swap resistance must use a function that checks them or verify before calling.

**Principles:** CP-1 over CP-3: keep strict `cw_fs` privacy checks for Formation's own data rather than weaken one shared helper for user-owned provider paths.

## Update through curl and the existing process adapter

**Recorded:** 2026-12 · `formation update`
**Superseded by:** [Update an npm install from the release, not the registry](#update-an-npm-install-from-the-release-not-the-registry), for running `npm` and the missing-`npm` report: `update` no longer runs npm
**Code anchors:** `crates/formation/src/command/update.rs`, `crates/formation/src/command/common/probe.rs`, `crates/formation-core/src/app/update/mod.rs`

### Context

`formation update` downloads release files, verifies release signatures, runs `npm` and starts the new binary. Scribe's settled design for its own update uses `curl` as a child rather than an HTTP client crate, behind a dedicated adapter. Formation already has one supervised-process adapter, `command/common/probe.rs`, which gives each child its own process group, a deadline, TERM then KILL and bounded output (`STD-03@2 §R11`–`§R15`, `§R22`).

### Decision

Every child goes through `probe.rs::run_process`: no fifth `#![expect]` module. Each has a fixed argument vector and no shell. `curl` adds `--proto =https`, a connect timeout and `--speed-limit`/`--speed-time`, so a stalled transfer ends before the deadline. Each child starts from a cleared environment plus one allowlist, `CHILD_ENV` (`STD-05@1 §R10`–`§R12`). `latest` resolves once to an exact tag (`STD-03@2 §R27`). The host runs `openssl` to verify the detached manifest signature. The core uses `sha2` to compute binary digests in process. When `npm` is missing, the report gives the exact `npm install -g` command. When `curl` is missing, a default run is refused with `update_curl`, since no target exists to name a command for; an exact-version standalone run reports the verified install command, which needs `curl` itself, and leaves the owner unchecked.

### Consequences

One adapter still owns every child Formation starts. **Cost:** `curl` and `openssl` are host requirements for a verified version change, including a version change through npm.

## Replace only a verified release binary

**Recorded:** 2026-12 · `formation update`
**Superseded by:** [Update an npm install from the release, not the registry](#update-an-npm-install-from-the-release-not-the-registry), for an npm install: the npm preflight before `npm install -g` is gone, and the binary inside the package goes through the same signed check and replace
**Code anchors:** `crates/formation-core/src/app/update/mod.rs`

### Context

`STD-03@2 §R29` asks for recorded provenance before overwriting. A location or file name does not show that the running executable is a release install; a checkout build sits in the same `~/.cargo/bin` or `~/.local/bin`.

### Decision

An executable is a standalone release install only when its SHA-256 matches its own version's signed checksum. A canonical path through `node_modules/@orbit-tools/formation` belongs to npm. The updater verifies the target manifest before invoking `npm install -g`. It reports an unrecognized standalone executable with the recovery command. That command fetches the signed manifest and binary under the same HTTPS-only curl policy, verifies them with the embedded key and installs the verified bytes. The recovery command executes only local tools (`STD-05@1 §R23`). The converge step starts the new binary only when its file name is `formation`, so a test harness never runs as the product (`STD-03@2 §R19`). Fixture tests serve a stand-in executable through a fake `curl` and sign the checksum manifest using an isolated key.

### Consequences

A checkout build stays in place. A standalone replacement reads the current and target signed manifests. The standalone `--check` uses the network to establish ownership and target availability.

## Update an npm install from the release, not the registry

**Recorded:** 2026-12 · `formation update`
**Code anchors:** `crates/formation-core/src/app/update/mod.rs::replace`, `crates/formation/src/command/update.rs`

### Context

`npm install -g` runs the package's lifecycle scripts, and the package's wrapper and installer script run on the next invocation. The npm registry alone vouches for those files; the signed release manifest (`formation-checksums.txt` and its `.sig`) covers the release binaries, the installer script and their sidecars, not the npm package. Checking the target manifest before `npm install -g` authenticates a digest, not the package npm then fetches and runs. A version string the installed wrapper prints does not authenticate any bytes.

### Decision

`update` never runs `npm`, any other package-registry code, the package wrapper or its installer. The binary inside an npm install (`node_modules/@orbit-tools/formation/binaries/formation`) is a release binary the installer fetched, so it goes through the same path as any release install: the manifest's signature must verify with the pinned key before any digest in it is trusted, the binary's SHA-256 must match its own version's signed digest, and it is replaced in place only by a target download that matches the target's signed digest. A missing or unverifiable target signature fails with `update_signature`, a target manifest without the platform asset with `update_resolve`, and a malformed entry or a different download with `update_checksum`, each before anything downloaded runs and with the installed binary left in place. A binary from an unsigned legacy release, or one changed since it was installed, is reported with the signed manual install command for its own directory, `binaries/`, and not replaced. This applies to any future channel: code from a source other than the release runs during `update` only after the signed release manifest authenticates it (`STD-05@1 §R23`).

### Consequences

During `update`, the only bytes that run are `curl`, `openssl` and the verified target binary, for the converge. The JSON report changes: an npm install reports `would_replace` or `replaced` with `owner: "npm"`; the actions `would_npm_install` and `npm_installed` and the error codes `update_npm` and `update_npm_verify` no longer occur, and `command` is never an `npm install` line. **Cost:** an updated npm install keeps the wrapper, installer and `package.json` of the version npm installed, so `npm ls -g` reports that version until the operator runs `npm install -g @orbit-tools/formation@<version>` themselves, and `curl` and `openssl` are needed for an npm update. A signed digest of the npm package in the release manifest would let `update` install the package's files as well.

**Principles:** CP-1 over CP-3: an npm install no longer upgrades its package metadata the way npm would, rather than run code nothing independent authenticated.

## Hold back a refused provider directory

**Recorded:** 2026-12 · `formation init`
**Code anchors:** `crates/formation-core/src/app/init/mod.rs::select`, `crates/formation-core/src/app/init/mod.rs::unselected`

### Context

The store adapter refuses a provider directory writable by group or other users (the adapter decision above). Auto-detection read every inspect failure as a missing directory, so the refusal vanished: a `0775` `~/.claude` was dropped from the report with no reason, or `no_provider` was reported while the directory sat there.

### Decision

Only `Entry::Missing` is absent. In the auto path a refused directory is reported as `skipped` with its refusal, and the providers that can install still do. When none can, the refusals are the error, every refused path named, and nothing is written. The alternative was to fail the whole auto run on any refusal, which blocks a provider that is fine. `--provider` still fails on its own refusal, since the caller named that provider.

### Consequences

A refusal shows on every run, with its path. **Cost:** a run where one provider is refused exits 0, so a script must read the `skipped` entry, not the exit code alone.

## Hooks name no CLI contract

**Recorded:** 2026-12 · `formation init`, `formation hook`
**Code anchors:** `plugin/hooks/claude.json`, `plugin/hooks/codex.json`, `plugin/hooks.json`, `crates/formation-core/src/composition.rs::compose_hook`

### Context

The platoon-command transition selects a command contract with `--cli-version`, and the matching host hooks must ship before the default changes ([platoon-command §6](../0-formation/references/released-cli.md#6-migration-and-verification)). While it lasts, one machine holds legacy room sessions and versioned group sessions under the same installed hooks, and a session can move from one contract to the other without its chat reloading the hooks.

### Decision

The shipped hook commands stay `formation hook --provider <client> --event <event>`, with no `--cli-version`, `--group` or room. The hook takes the session ID from the client's input and lets that session's binding choose the route: the indexed route in `formation.sqlite3` for a versioned seat, and the recorded pointer only for a verified legacy room seat. A home database that cannot be read refuses the hook rather than falling back to the pointer. The alternative was to add `--cli-version 2` to every template. That would select nothing a hook uses, change the hooks and so ask every Codex user to trust them again, and an older `formation` on `PATH` would reject the flag as unknown. The exit depends on placement: after `hook`, as the shipped template places it, the older parser's hook-first special case returns the ordinary hook diagnostic with exit 1; before `hook` it avoids that case and can exit 2 with a usage error, which Claude's `asyncRewake` Stop hook shows in the chat as a wake. So any such wake is scoped to placements that return exit 2.

### Consequences

One installed set of hooks serves both contracts, and a later default switch needs no hook refresh for routing. That switch came with the [removal of the legacy commands](../0-formation/4_decisions.md#legacy-commands-are-removed-at-once-deviating-from-std-017-r35): the pointer route is gone, and the installed hooks did not change. Tests pin the template commands and run them against both kinds of session. **Cost:** hook routing cannot be pinned per installation. A future hook option that does depend on the contract must be added to the templates as a new release, refreshed by `init`, and trusted again in Codex.

**Principles:** CP-3 and CP-1: one hook command per event and client, whichever contract the seat joined under, and a refusal instead of a guessed route when the database cannot be read.
