---
title: Formation — Setup decisions
owner: claude
created_date: 2026-12-05
updated_date: 2026-12-13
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

`init` detects the plugin and skips that provider, naming the uninstall command. `make update-plugins` is unchanged.

### Consequences

A checkout host keeps working as before. **Cost:** detection reads each client's own records (`installed_plugins.json`, `config.toml`), which can change shape between client versions.

## A store file adapter for provider directories

**Recorded:** 2026-12 · `formation init`
**Code anchors:** `crates/formation-store/src/repository/scaffold.rs`

### Context

`clippy.toml` sends every file access through `cw_fs`, which refuses files and directories open to group or other bits and writes only `0600`. Provider configuration is commonly `0644`/`0755`, and the skill's probe scripts must be executable.

### Decision

`repository/scaffold.rs` carries the one module-level exemption from the file entries. It reads without following links, refuses anything writable by group or other users, writes through `cw_fs::write_atomic` and then sets the mode. The one read that does not refuse on mode is `peek`, which detects a provider's plugin registry (`installed_plugins.json`, Codex's `config.toml`) or the presence of the Antigravity plugin directory. `init` never writes the two registries, so `peek` reads them whatever their mode; the mode a provider creates them with is the provider's, and no fixture here establishes it. `peek` still refuses a regular file over 4 MiB and does not follow a link. For Antigravity, `init` writes the same directory once it manages the provider, so the exemption covers only the unmanaged read.

### Consequences

The private-data rules stay intact for rooms and sessions. **Cost:** a second file path to review; it is confined to one module.

## Update through curl and the existing process adapter

**Recorded:** 2026-12 · `formation update`
**Code anchors:** `crates/formation/src/command/update.rs`, `crates/formation/src/command/common/probe.rs`, `crates/formation-core/src/app/update/mod.rs`

### Context

`formation update` downloads release files, verifies release signatures, runs `npm` and starts the new binary. Scribe's settled design for its own update uses `curl` as a child rather than an HTTP client crate, behind a dedicated adapter. Formation already has one supervised-process adapter, `command/common/probe.rs`, which gives each child its own process group, a deadline, TERM then KILL and bounded output (`STD-03@2 §R11`–`§R15`, `§R22`).

### Decision

Every child goes through `probe.rs::run_process`: no fifth `#![expect]` module. Each has a fixed argument vector and no shell. `curl` adds `--proto =https`, a connect timeout and `--speed-limit`/`--speed-time`, so a stalled transfer ends before the deadline. Each child starts from a cleared environment plus one allowlist, `CHILD_ENV` (`STD-05@1 §R10`–`§R12`). `latest` resolves once to an exact tag (`STD-03@2 §R27`). The host runs `openssl` to verify the detached manifest signature. The core uses `sha2` to compute binary digests in process. When `npm` is missing, the report gives the exact `npm install -g` command. When `curl` is missing, a default run is refused with `update_curl`, since no target exists to name a command for; an exact-version standalone run reports the verified install command, which needs `curl` itself, and leaves the owner unchecked.

### Consequences

One adapter still owns every child Formation starts. **Cost:** `curl` and `openssl` are host requirements for a verified version change, including a version change through npm.

## Replace only a verified release binary

**Recorded:** 2026-12 · `formation update`
**Code anchors:** `crates/formation-core/src/app/update/mod.rs`

### Context

`STD-03@2 §R29` asks for recorded provenance before overwriting. A location or file name does not show that the running executable is a release install; a checkout build sits in the same `~/.cargo/bin` or `~/.local/bin`.

### Decision

An executable is a standalone release install only when its SHA-256 matches its own version's signed checksum. A canonical path through `node_modules/@orbit-tools/formation` belongs to npm. The updater verifies the target manifest before invoking `npm install -g`. It reports an unrecognized standalone executable with the recovery command. That command fetches the signed manifest and binary under the same HTTPS-only curl policy, verifies them with the embedded key and installs the verified bytes. The recovery command executes only local tools (`STD-05@1 §R23`). The converge step starts the new binary only when its file name is `formation`, so a test harness never runs as the product (`STD-03@2 §R19`). Fixture tests serve a stand-in executable through a fake `curl` and sign the checksum manifest using an isolated key.

### Consequences

A checkout build stays in place. A standalone replacement reads the current and target signed manifests. The standalone `--check` uses the network to establish ownership and target availability.

## Hold back a refused provider directory

**Recorded:** 2026-12 · `formation init`
**Code anchors:** `crates/formation-core/src/app/init/mod.rs::select`, `crates/formation-core/src/app/init/mod.rs::unselected`

### Context

The store adapter refuses a provider directory writable by group or other users (the adapter decision above). Auto-detection read every inspect failure as a missing directory, so the refusal vanished: a `0775` `~/.claude` was dropped from the report with no reason, or `no_provider` was reported while the directory sat there.

### Decision

Only `Entry::Missing` is absent. In the auto path a refused directory is reported as `skipped` with its refusal, and the providers that can install still do. When none can, the refusals are the error, every refused path named, and nothing is written. The alternative was to fail the whole auto run on any refusal, which blocks a provider that is fine. `--provider` still fails on its own refusal, since the caller named that provider.

### Consequences

A refusal shows on every run, with its path. **Cost:** a run where one provider is refused exits 0, so a script must read the `skipped` entry, not the exit code alone.
