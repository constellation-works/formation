---
title: Formation — Setup decisions
owner: claude
created_date: 2026-12-05
updated_date: 2026-12-05
last_validated: 2026-12-05
status: Draft
feature: setup
doc_role: decisions
type: design
summary: Why `formation init` works in user scope, skips plugin-managed providers and has its own file adapter.
tags: [setup]
paths: ["crates/formation-core/src/app/init/**", "crates/formation-store/src/repository/scaffold.rs"]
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

`repository/scaffold.rs` carries the one module-level exemption from the file entries. It reads without following links, refuses anything writable by group or other users, writes through `cw_fs::write_atomic` and then sets the mode.

### Consequences

The private-data rules stay intact for rooms and sessions. **Cost:** a second file path to review; it is confined to one module.
